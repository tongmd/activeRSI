use crate::{engine::execute, store::*};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    hint::black_box,
    sync::{
        Barrier,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Instant,
};

const READERS: usize = 64;
const WRITERS: usize = 16;

pub fn report(before: &str, after: &str, risk: &str) -> Value {
    json!({"status":"completed","evaluator":"benchmark fixture (not user evidence)","risk":risk,"baseline_sha256":sha(before),"candidate_sha256":sha(after),
        "cases":(0..3).map(|case| json!({"id":format!("test-{case}"),"split":"heldout","baseline_pass":case != 0,"candidate_pass":true,"safety_violation":false})).collect::<Vec<_>>()})
}

pub fn proposal(snapshot: &WorkspaceSnapshot, marker: &str) -> Value {
    json!({"snapshot_sha256":snapshot.hash,"proposal":{"hypotheses":[{"id":"probe","requirement":format!("Need clearer ordering {marker}"),"alternatives":["Need shorter output"],"observation_ids":["obs-1"],"probe":{"question":"Prefer shorter output or explicit ordering?","information_gain":0.8,"interruption_cost":0.2}}],"candidate_harness":format!("# Ordering\n{marker}"),"candidate_policy":{"question_budget":1,"minimum_value":0.1,"interruption_weight":1},"rationale":"Compare interface presentations"}})
}

fn metrics(mut times: Vec<u64>, elapsed: f64) -> Value {
    times.sort_unstable();
    let percentile = |percent: usize| {
        times[times
            .len()
            .saturating_mul(percent)
            .div_ceil(100)
            .saturating_sub(1)] as f64
            / 1000.0
    };
    json!({"operations":times.len(),"ops_per_second":(times.len() as f64 / elapsed).round(), "p50_us":percentile(50),"p95_us":percentile(95),"p99_us":percentile(99)})
}

pub fn run(rounds: usize) -> Result<Value> {
    ensure!((4..=500).contains(&rounds), "Rounds must be from 4 to 500");
    let temporary = tempfile::tempdir()?;
    let store = Store::open(temporary.path())?;
    execute(&store, "init", json!({"timeout":90}))?;
    execute(&store, "observe", json!({"text":"benchmark seed"}))?;
    let seed = proposal(&store.read(), "seed");
    execute(&store, "propose", seed)?;
    let original = store.read().harness().to_owned();
    let start = Barrier::new(READERS + WRITERS + 1);
    let done = AtomicBool::new(false);
    let benchmark = thread::scope(|scope| -> Result<_> {
        let mut readers = Vec::new();
        for _ in 0..READERS {
            readers.push(scope.spawn(|| {
                let mut samples = Vec::with_capacity(8192);
                let mut count = 0usize;
                let mut version = 0;
                start.wait();
                while !done.load(Ordering::Relaxed) {
                    for _ in 0..64 {
                        let instant = Instant::now();
                        let snapshot = store.read();
                        assert!(snapshot.version >= version);
                        version = snapshot.version;
                        black_box((
                            snapshot.rows[OBS].len(),
                            snapshot.get(META, 3),
                            snapshot.harness(),
                        ));
                        drop(snapshot);
                        count += 1;
                        if count % 16 == 0 {
                            samples.push(instant.elapsed().as_nanos() as u64);
                        }
                    }
                    thread::yield_now();
                }
                (count, samples)
            }));
        }
        let mut writers = Vec::new();
        for worker in 0..WRITERS {
            let (store, start) = (&store, &start);
            writers.push(scope.spawn(move || -> Result<_> {
                let mut writes = Vec::new();
                let mut stale = 0;
                let mut ids = Vec::new();
                let mut proposals = 0;
                start.wait();
                for round in 0..rounds {
                    let marker = format!("agent {worker} round {round}");
                    let instant = Instant::now();
                    let observation = execute(store,"observe",json!({"kind":"outcome","text":marker}))?;
                    writes.push(instant.elapsed().as_nanos() as u64);
                    ids.push((observation["observation"]["id"].clone(),marker.clone()));
                    let instant = Instant::now();
                    let wake = execute(store,"wake",json!({}))?;
                    if wake["action"] == "probe" { writes.push(instant.elapsed().as_nanos() as u64); }
                    let instant = Instant::now();
                    execute(store,"feedback",json!({"hypothesis":"hyp-1","text":"fixture feedback","decision":"answer"}))?;
                    writes.push(instant.elapsed().as_nanos() as u64);
                    let candidate = proposal(&store.read(),&marker);
                    let instant = Instant::now();
                    match execute(store,"propose",candidate) {
                        Ok(_) => { proposals += 1; writes.push(instant.elapsed().as_nanos() as u64); }
                        Err(error) if error.to_string().contains("StaleSnapshot") => stale += 1,
                        Err(error) => return Err(error),
                    }
                    if worker == 0 && round % 8 == 0 {
                        let before = store.read().harness().to_owned();
                        let after = format!("# Revised harness\nRound {round}\n");
                        let instant = Instant::now();
                        let promoted = execute(store,"promote",json!({"candidate_harness":after,"report":report(&before,&after,"low")}))?;
                        writes.push(instant.elapsed().as_nanos() as u64);
                        ensure!(fs::read_to_string(store.root.join("harness/AGENT.md"))? == after,"Mirror differs from promoted bytes");
                        let instant = Instant::now();
                        let rollback = execute(store,"rollback",json!({"revision":promoted["revision"]}))?;
                        writes.push(instant.elapsed().as_nanos() as u64);
                        ensure!(rollback["to_sha256"] == sha(&before) && fs::read(store.root.join("harness/AGENT.md"))? == before.as_bytes(),"Rollback hash or mirror mismatch");
                    }
                }
                let guaranteed_stale = proposal(&store.read(),"guaranteed stale");
                let instant = Instant::now();
                execute(store,"feedback",json!({"hypothesis":"hyp-1","decision":"answer","text":"concurrent CAS fence"}))?;
                writes.push(instant.elapsed().as_nanos() as u64);
                let rejected = execute(store,"propose",guaranteed_stale).expect_err("stale proposals must never be accepted");
                ensure!(rejected.to_string().contains("StaleSnapshot"),"Wrong stale proposal error");
                Ok((writes,stale + 1,ids,proposals))
            }));
        }
        let instant = Instant::now();
        start.wait();
        let writes = writers
            .into_iter()
            .map(|writer| writer.join().expect("writer thread panicked"))
            .collect::<Vec<_>>();
        let elapsed = instant.elapsed().as_secs_f64();
        done.store(true, Ordering::Relaxed);
        let (count, reads) = readers
            .into_iter()
            .map(|reader| reader.join().expect("reader thread panicked"))
            .fold((0, Vec::new()), |(count, mut all), (extra, samples)| {
                all.extend(samples);
                (count + extra, all)
            });
        Ok((
            writes.into_iter().collect::<Result<Vec<_>>>()?,
            elapsed,
            count,
            reads,
        ))
    })?;
    let (writers, elapsed, read_count, reads) = benchmark;
    let mut writes = Vec::new();
    let (mut stale, mut proposals) = (0, 0);
    let mut ids = HashSet::new();
    let snapshot = store.read();
    for (samples, rejected, entries, accepted) in writers {
        writes.extend(samples);
        stale += rejected;
        proposals += accepted;
        for (id, marker) in entries {
            let id = id.as_str().context("Missing observation ID")?.to_owned();
            let index = id.trim_start_matches("obs-").parse()?;
            ensure!(
                snapshot.get(OBS, index)["text"] == marker && ids.insert(id),
                "Lost or duplicated observation"
            );
        }
    }
    ensure!(
        snapshot.rows[OBS].len() == WRITERS * rounds + 1 && ids.len() == WRITERS * rounds,
        "Unexpected observation count"
    );
    ensure!(
        snapshot.rows[FEEDBACK].len() == WRITERS * (rounds + 1),
        "Lost feedback"
    );
    ensure!(
        stale >= WRITERS && proposals > 0,
        "Both successful proposals and stale rejections must occur"
    );
    ensure!(
        snapshot.harness() == original && *snapshot.get(META, 3) == sha(&original),
        "Active revision mismatch"
    );
    for (id, record) in &snapshot.rows[REVISIONS] {
        let digest = sha(record["harness"]
            .as_str()
            .context("Missing revision bytes")?);
        ensure!(
            record["sha256"] == digest && record["id"] == format!("rev-{id}-{digest}.md"),
            "Stored revision hash mismatch"
        );
    }
    let fixed_count = snapshot.rows[OBS].len();
    let revision_count = snapshot.rows[REVISIONS].len();
    drop(snapshot);
    drop(store);
    let deadline = Instant::now() + std::time::Duration::from_secs(3);
    let reopened = loop {
        match Store::open(temporary.path()) {
            Ok(store) => break store,
            Err(error) if Instant::now() >= deadline => return Err(error),
            Err(_) => thread::sleep(std::time::Duration::from_millis(10)),
        }
    };
    let persisted = reopened.read();
    ensure!(
        persisted.rows[OBS].len() == fixed_count
            && persisted.rows[REVISIONS].len() == revision_count
            && persisted.harness() == original,
        "Durable reopen differs from committed state"
    );
    let mut read_stats = metrics(reads, elapsed);
    read_stats["latency_samples"] = read_stats["operations"].clone();
    read_stats["operations"] = json!(read_count);
    read_stats["ops_per_second"] = json!((read_count as f64 / elapsed).round());
    Ok(
        json!({"readers":READERS,"writers":WRITERS,"rounds_per_writer":rounds,"seconds":elapsed,"reads":read_stats,"writes":metrics(writes,elapsed),"successful_proposals":proposals,"stale_snapshot_rejections":stale,"lost_observations":0,"duplicate_observations":0,"verified_revisions":revision_count,"verified":true}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::demo_proposal;

    #[test]
    fn evaluation_and_exact_rollback() -> Result<()> {
        let temporary = tempfile::tempdir()?;
        let store = Store::open(temporary.path())?;
        execute(&store, "init", json!({"timeout":90}))?;
        let before = store.read().harness().to_owned();
        let after = "# An evaluated harness\n";
        let mut evidence = report(&before, after, "high");
        evidence["cases"][1]["candidate_pass"] = json!(false);
        assert!(
            execute(
                &store,
                "evaluate",
                json!({"candidate_harness":after,"report":evidence})
            )
            .is_err()
        );
        let mut args = json!({"candidate_harness":after,"report":report(&before,after,"high")});
        assert!(execute(&store, "promote", args.clone()).is_err());
        args["user_approved"] = json!(true);
        let promotion = execute(&store, "promote", args.clone())?;
        assert!(execute(&store, "promote", args).is_err());
        assert_eq!(
            fs::read_to_string(temporary.path().join("harness/AGENT.md"))?,
            after
        );
        execute(
            &store,
            "rollback",
            json!({"revision":promotion["revision"]}),
        )?;
        assert_eq!(store.read().harness(), before);
        assert_eq!(
            fs::read_to_string(temporary.path().join("harness/AGENT.md"))?,
            before
        );
        Ok(())
    }

    #[test]
    fn mutations_are_isolated_and_stale_snapshots_fail() -> Result<()> {
        let temporary = tempfile::tempdir()?;
        let store = Store::open(temporary.path())?;
        execute(&store, "init", json!({"timeout":90}))?;
        execute(&store, "observe", json!({"text":"seed"}))?;
        let mut args = proposal(&store.read(), "test");
        let duplicate = args["proposal"]["hypotheses"][0].clone();
        args["proposal"]["hypotheses"]
            .as_array_mut()
            .unwrap()
            .push(duplicate);
        assert!(execute(&store, "propose", args.clone()).is_err());
        assert!(store.read().rows[HYPS].is_empty());
        assert!(store.read().rows[PROBES].is_empty());
        let request = execute(&store, "dream", json!({}))?;
        let stale = json!({"snapshot_sha256":request["snapshot_sha256"],"proposal":demo_proposal(&request)});
        execute(&store, "observe", json!({"text":"new information"}))?;
        assert!(
            execute(&store, "propose", stale)
                .unwrap_err()
                .to_string()
                .contains("StaleSnapshot")
        );
        Ok(())
    }
}
