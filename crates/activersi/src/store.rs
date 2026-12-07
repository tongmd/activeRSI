use anyhow::{Context, Result, bail, ensure};
use arc_swap::ArcSwap;
use im::OrdMap;
use redb::{Database, ReadableTable, TableDefinition};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const LIMIT: u64 = 1_000_000;
pub const OBS: usize = 0;
pub const HYPS: usize = 1;
pub const PROBES: usize = 2;
pub const CYCLES: usize = 3;
pub const FEEDBACK: usize = 4;
pub const EVAL: usize = 5;
pub const REVISIONS: usize = 6;
pub const META: usize = 7;

const TABLES: [TableDefinition<u64, &[u8]>; 8] = [
    TableDefinition::new("observations"),
    TableDefinition::new("hypotheses"),
    TableDefinition::new("probes"),
    TableDefinition::new("dream_cycles"),
    TableDefinition::new("feedback"),
    TableDefinition::new("evaluations"),
    TableDefinition::new("revisions"),
    TableDefinition::new("metadata"),
];

#[derive(Clone, Default)]
pub struct WorkspaceSnapshot {
    pub rows: [OrdMap<u64, Arc<Value>>; 8],
    pub version: u64,
    pub hash: String,
}

impl WorkspaceSnapshot {
    pub fn get(&self, table: usize, key: u64) -> &Value {
        self.rows[table].get(&key).map_or(&Value::Null, Arc::as_ref)
    }

    pub fn harness(&self) -> &str {
        self.get(META, 1).as_str().unwrap_or_default()
    }

    pub fn initialized(&self) -> bool {
        !self.harness().is_empty()
    }
}

pub fn sha(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}

pub fn stamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

pub fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let pending = prepare_file(path, bytes)?;
    publish_file(pending, path)
}

fn prepare_file(path: &Path, bytes: &[u8]) -> Result<tempfile::NamedTempFile> {
    let parent = path.parent().context("Missing parent directory")?;
    fs::create_dir_all(parent)?;
    let mut pending = tempfile::NamedTempFile::new_in(parent)?;
    pending.write_all(bytes)?;
    pending.as_file().sync_all()?;
    Ok(pending)
}

fn publish_file(pending: tempfile::NamedTempFile, path: &Path) -> Result<()> {
    pending.persist(path)?;
    File::open(path.parent().context("Missing parent directory")?)?.sync_all()?;
    Ok(())
}

pub struct Edit {
    pub snapshot: WorkspaceSnapshot,
    changes: Vec<(usize, u64, Arc<Value>)>,
}

impl Edit {
    pub fn put(&mut self, table: usize, key: u64, value: Value) {
        let value = Arc::new(value);
        self.snapshot.rows[table].insert(key, value.clone());
        self.changes.push((table, key, value));
    }

    pub fn append(&mut self, table: usize, value: Value) -> u64 {
        let key = self.next(table);
        self.put(table, key, value);
        key
    }

    pub fn next(&self, table: usize) -> u64 {
        self.snapshot.rows[table]
            .get_max()
            .map_or(1, |(key, _)| key + 1)
    }

    fn seal(&mut self) -> Result<()> {
        if !self.changes.is_empty() {
            self.snapshot.version += 1;
            self.snapshot.hash = sha(serde_json::to_vec(&json!([
                self.snapshot.hash,
                self.snapshot.version,
                self.changes
                    .iter()
                    .map(|(table, key, value)| json!([table, key, value.as_ref()]))
                    .collect::<Vec<_>>()
            ]))?);
            self.put(META, 0, json!([self.snapshot.version, self.snapshot.hash]));
        }
        Ok(())
    }
}

type Mutation = Box<dyn FnOnce(&mut Edit) -> Result<Value> + Send>;
type Job = (Mutation, mpsc::Sender<Result<Value>>);
type Reply = (mpsc::Sender<Result<Value>>, Result<Value>, bool);

#[derive(Clone)]
pub struct Store {
    snapshot: Arc<ArcSwap<WorkspaceSnapshot>>,
    queue: mpsc::SyncSender<Job>,
    pub root: PathBuf,
}

impl Store {
    pub fn open(root: &Path) -> Result<Self> {
        let database = Database::create(root.join("activersi.redb"))?;
        let mut initial = WorkspaceSnapshot::default();
        let transaction = database.begin_write()?;
        for (index, definition) in TABLES.iter().enumerate() {
            let table = transaction.open_table(*definition)?;
            for row in table.iter()? {
                let (key, value) = row?;
                initial.rows[index].insert(
                    key.value(),
                    Arc::new(serde_json::from_slice(value.value())?),
                );
            }
        }
        transaction.commit()?;
        if initial.initialized() {
            ensure!(
                *initial.get(META, 3) == sha(initial.harness()),
                "Active harness integrity check failed"
            );
            initial.version = initial.get(META, 0)[0]
                .as_u64()
                .context("Missing snapshot version")?;
            initial.hash = initial.get(META, 0)[1]
                .as_str()
                .context("Missing snapshot hash")?
                .to_owned();
            let path = root.join("harness/AGENT.md");
            if fs::read(&path).ok().as_deref() != Some(initial.harness().as_bytes()) {
                atomic(&path, initial.harness().as_bytes())?;
            }
        }
        let snapshot = Arc::new(ArcSwap::from_pointee(initial));
        let (queue, receiver) = mpsc::sync_channel(128);
        let view = snapshot.clone();
        let path = root.join("harness/AGENT.md");
        thread::Builder::new()
            .name("activersi-writer".into())
            .spawn(move || {
                while let Ok(first) = receiver.recv() {
                    let mut batch = vec![first];
                    let deadline = Instant::now() + Duration::from_micros(300);
                    while batch.len() < 32 {
                        match receiver
                            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                        {
                            Ok(job) => batch.push(job),
                            Err(_) => break,
                        }
                    }
                    commit(&database, &view, &path, batch);
                }
            })?;
        Ok(Self {
            snapshot,
            queue,
            root: root.to_path_buf(),
        })
    }

    pub fn read(&self) -> impl std::ops::Deref<Target = Arc<WorkspaceSnapshot>> + use<> {
        self.snapshot.load()
    }

    pub fn write(
        &self,
        operation: impl FnOnce(&mut Edit) -> Result<Value> + Send + 'static,
    ) -> Result<Value> {
        let (sender, receiver) = mpsc::channel();
        match self.queue.try_send((Box::new(operation), sender)) {
            Ok(()) => receiver
                .recv()
                .context("Writer stopped before acknowledgement; inspect status")?,
            Err(mpsc::TrySendError::Full(_)) => {
                bail!("Overloaded: writer queue is full; retry with backoff")
            }
            Err(mpsc::TrySendError::Disconnected(_)) => bail!("Workspace writer stopped"),
        }
    }
}

fn commit(database: &Database, view: &ArcSwap<WorkspaceSnapshot>, path: &Path, batch: Vec<Job>) {
    let previous = view.load_full();
    let mut next = (*previous).clone();
    let mut changes = Vec::new();
    let mut replies: Vec<Reply> = Vec::with_capacity(batch.len());
    let mut mirror_pending = None;
    for (operation, sender) in batch {
        let mut edit = Edit {
            snapshot: next.clone(),
            changes: Vec::new(),
        };
        let result = operation(&mut edit).and_then(|reply| {
            edit.seal()?;
            if next.harness() != edit.snapshot.harness() {
                mirror_pending = Some(prepare_file(path, edit.snapshot.harness().as_bytes())?);
            }
            Ok(reply)
        });
        let changed = result.is_ok() && !edit.changes.is_empty();
        if changed {
            next = edit.snapshot;
            changes.extend(edit.changes);
        }
        replies.push((sender, result, changed));
    }
    let committed = (|| -> Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        let transaction = database.begin_write()?;
        for (index, key, value) in changes {
            transaction
                .open_table(TABLES[index])?
                .insert(key, serde_json::to_vec(value.as_ref())?.as_slice())?;
        }
        transaction.commit()?;
        view.store(Arc::new(next));
        Ok(())
    })();
    let (failed, mirror) = match committed {
        Ok(()) => (
            None,
            mirror_pending.and_then(|file| publish_file(file, path).err()),
        ),
        Err(error) => (Some(error), None),
    };
    if let Some(error) = &mirror {
        eprintln!("activeRSI: harness mirror requires repair: {error:#}");
    }
    for (sender, mut result, changed) in replies {
        if let Some(error) = failed.as_ref().filter(|_| changed) {
            result = Err(anyhow::anyhow!(
                "Batch not acknowledged: {error:#}; inspect status before retrying"
            ));
        } else if changed && mirror.is_some() {
            if let Ok(Value::Object(reply)) = &mut result {
                reply.insert("warning".into(), json!("Committed to redb; harness mirror failed. Restart the workspace service to repair it."));
            }
        }
        let _ = sender.send(result);
    }
}

pub fn check_id(value: &str) -> Result<()> {
    ensure!(
        value.len() == 64
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
        "Expected lowercase SHA-256"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_queue_rejects_before_admission_while_snapshot_reads_continue() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let store = Store::open(directory.path())?;
        thread::scope(|scope| -> Result<()> {
            let (started, running) = mpsc::channel();
            let (release, blocked) = mpsc::channel();
            let store_ref = &store;
            let first = scope.spawn(move || {
                store_ref.write(move |edit| {
                    started.send(())?;
                    blocked.recv_timeout(Duration::from_secs(5))?;
                    edit.put(OBS, 1, json!("admitted"));
                    Ok(Value::Null)
                })
            });
            running.recv_timeout(Duration::from_secs(5))?;
            let mut replies = Vec::new();
            for _ in 0..128 {
                let (reply, wait) = mpsc::channel();
                store
                    .queue
                    .try_send((Box::new(|_| Ok(Value::Null)), reply))
                    .map_err(|_| anyhow::anyhow!("Queue filled early"))?;
                replies.push(wait);
            }
            let overloaded = store.write(|_| panic!("an overloaded write must not execute"));
            assert!(overloaded.unwrap_err().to_string().contains("Overloaded"));
            assert!(store.read().get(OBS, 1).is_null());
            release.send(())?;
            first.join().expect("writer client panicked")?;
            for wait in replies {
                wait.recv_timeout(Duration::from_secs(5))??;
            }
            assert!(*store.read().get(OBS, 1) == "admitted");
            Ok(())
        })
    }

    #[test]
    fn mirror_preparation_error_does_not_poison_unrelated_observations() -> Result<()> {
        let directory = tempfile::tempdir()?;
        fs::write(directory.path().join("harness"), "blocks mirror directory")?;
        let database = Database::create(directory.path().join("test.redb"))?;
        let view = ArcSwap::from_pointee(WorkspaceSnapshot::default());
        let (failure, failed) = mpsc::channel();
        let (success, succeeded) = mpsc::channel();
        commit(
            &database,
            &view,
            &directory.path().join("harness/AGENT.md"),
            vec![
                (
                    Box::new(|edit| {
                        edit.put(META, 1, json!("new harness"));
                        Ok(Value::Null)
                    }),
                    failure,
                ),
                (
                    Box::new(|edit| {
                        edit.put(OBS, 1, json!("kept"));
                        Ok(Value::Null)
                    }),
                    success,
                ),
            ],
        );
        assert!(failed.recv()?.is_err());
        succeeded.recv()??;
        assert!(view.load().harness().is_empty());
        assert!(*view.load().get(OBS, 1) == "kept");
        Ok(())
    }
}
