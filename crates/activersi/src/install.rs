use crate::store::{atomic, sha};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};
use toml_edit::{Array, DocumentMut, Item, Table, value};

const TARGETS: [&str; 6] = [
    "dsh",
    "codex",
    "claude",
    "antigravity",
    "opencode",
    "cursor",
];
const SKILL: [(&str, &str); 3] = [
    (
        "SKILL.md",
        include_str!("../../../skills/active-rsi/SKILL.md"),
    ),
    (
        "agents/openai.yaml",
        include_str!("../../../skills/active-rsi/agents/openai.yaml"),
    ),
    (
        "references/protocol.md",
        include_str!("../../../skills/active-rsi/references/protocol.md"),
    ),
];
const DSH: [(&str, &str); 4] = [
    ("index.mjs", include_str!("../../../plugins/dsh/index.mjs")),
    (
        "bridge.mjs",
        include_str!("../../../plugins/dsh/bridge.mjs"),
    ),
    (
        "host_bridge.py",
        include_str!("../../../plugins/dsh/host_bridge.py"),
    ),
    (
        "package.json",
        include_str!("../../../plugins/dsh/package.json"),
    ),
];

type FileChange = (String, PathBuf, Option<Vec<u8>>, Vec<u8>);

struct Plan<'a> {
    home: &'a Path,
    workspace: &'a Path,
    binary: PathBuf,
    changes: Vec<FileChange>,
    notes: Vec<Value>,
}

fn original(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            ensure!(
                meta.is_file(),
                "Refusing to replace non-regular file: {}",
                path.display()
            );
            Ok(Some(fs::read(path)?))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

impl Plan<'_> {
    fn change(
        &mut self,
        target: &str,
        path: PathBuf,
        before: Option<Vec<u8>>,
        after: impl Into<Vec<u8>>,
    ) {
        let after = after.into();
        if before.as_deref() == Some(after.as_slice()) {
            self.notes
                .push(json!({"target":target,"path":path,"action":"unchanged"}));
        } else {
            self.changes.push((target.to_owned(), path, before, after));
        }
    }

    fn files(&mut self, target: &str, base: &Path, assets: &[(&str, &str)]) -> Result<()> {
        for (name, content) in assets {
            let path = base.join(name);
            let before = original(&path)?;
            self.change(target, path, before, content.as_bytes());
        }
        Ok(())
    }

    fn mcp_json(&mut self, target: &str, path: PathBuf) -> Result<()> {
        let before = original(&path)?;
        let mut document: Value = before
            .as_ref()
            .map(|bytes| serde_json::from_slice(bytes))
            .transpose()?
            .unwrap_or_else(|| json!({}));
        let root = document
            .as_object_mut()
            .context("Expected JSON object in MCP configuration")?;
        let field = if target == "opencode" {
            "mcp"
        } else {
            "mcpServers"
        };
        let servers = root
            .entry(field)
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .context("Expected MCP server map")?;
        let entry = if target == "opencode" {
            json!({"type":"local","command":[self.binary,"--workspace",self.workspace,"mcp"],"enabled":true})
        } else {
            json!({"type":"stdio","command":self.binary,"args":["--workspace",self.workspace,"mcp"]})
        };
        if servers.get("activersi") == Some(&entry) {
            self.notes
                .push(json!({"target":target,"path":path,"action":"unchanged"}));
            return Ok(());
        }
        servers.insert("activersi".into(), entry);
        self.change(
            target,
            path,
            before,
            format!("{}\n", serde_json::to_string_pretty(&document)?),
        );
        Ok(())
    }

    fn codex(&mut self, base: &Path) -> Result<()> {
        let path = base.join("config.toml");
        let before = original(&path)?;
        let mut config: DocumentMut = before
            .as_deref()
            .map(std::str::from_utf8)
            .transpose()?
            .unwrap_or_default()
            .parse()?;
        let mut args = Array::new();
        args.push("--workspace");
        args.push(self.workspace.to_str().context("Non-UTF-8 workspace")?);
        args.push("mcp");
        if !config.contains_key("mcp_servers") {
            config["mcp_servers"] = Item::Table(Table::new());
        }
        let servers = config["mcp_servers"]
            .as_table_like_mut()
            .context("Expected Codex mcp_servers table")?;
        if servers.get("activersi").is_none() {
            servers.insert("activersi", Item::Table(Table::new()));
        }
        let entry = servers
            .get_mut("activersi")
            .and_then(Item::as_table_like_mut)
            .context("Expected Codex activersi table")?;
        let binary = self.binary.to_str().context("Non-UTF-8 binary path")?;
        if entry.get("command").and_then(Item::as_str) != Some(binary) {
            entry.insert("command", value(binary));
        }
        if entry.get("args").and_then(Item::as_array).map(|items| {
            items
                .iter()
                .map(toml_edit::Value::as_str)
                .collect::<Vec<_>>()
        }) != Some(args.iter().map(toml_edit::Value::as_str).collect())
        {
            entry.insert("args", value(args));
        }
        self.change("codex", path, before, config.to_string());
        Ok(())
    }

    fn dsh(&mut self) -> Result<()> {
        let mut homes = BTreeSet::from([
            self.home.join(".dsh"),
            self.home.join(".local/share/harness-telegram/deepseek/dsh"),
        ]);
        if let Some(path) = std::env::var_os("DSH_HOME") {
            homes.insert(std::path::absolute(path)?);
        }
        let mut found = false;
        for home in homes {
            let Ok(profiles) = home.join("profiles").read_dir() else {
                continue;
            };
            for profile in profiles {
                let profile = profile?.path();
                let patch = profile.join("cordis.patch.yml");
                if !patch.is_file() && !profile.join("cordis.yml").is_file() {
                    continue;
                }
                found = true;
                let base = profile.join("activersi-plugin");
                let before = original(&patch)?;
                let existing = std::str::from_utf8(before.as_deref().unwrap_or_default())?;
                let start = "# >>> activeRSI managed >>>";
                let end = "# <<< activeRSI managed <<<";
                let unmanaged = if let Some((first, rest)) = existing.split_once(start) {
                    let (_, last) = rest
                        .split_once(end)
                        .context("Unterminated activeRSI managed block")?;
                    format!("{first}{}", last.strip_prefix('\n').unwrap_or(last))
                } else {
                    existing.to_owned()
                };
                if !unmanaged.trim().is_empty() {
                    let tree: serde_yaml::Value = serde_yaml::from_str(&unmanaged)?;
                    let layers = if tree.is_null() {
                        None
                    } else {
                        Some(
                            tree.as_sequence()
                                .context("DSH patch is not a patch-list")?,
                        )
                    };
                    if layers.into_iter().flatten().any(|patch| {
                        patch["id"].as_str() == Some("activersi")
                            || patch["insert"]
                                .as_sequence()
                                .into_iter()
                                .flatten()
                                .any(|entry| entry["id"].as_str() == Some("activersi"))
                    }) {
                        self.notes.push(json!({"target":"dsh","path":patch,"action":"preserved existing unmanaged activeRSI entry"}));
                        continue;
                    }
                    ensure!(
                        !unmanaged.trim_end().ends_with("..."),
                        "DSH patch ends with a YAML document marker; cannot safely append"
                    );
                }
                let overlay = json!([{"insert":[{"id":"activersi","name":base.join("index.mjs"),"config":{"workspace":self.workspace,"binary":self.binary}}]}]);
                let mut updated = unmanaged;
                if !updated.is_empty() && !updated.ends_with('\n') {
                    updated.push('\n');
                }
                updated.push_str(&format!(
                    "{start}\n{}{end}\n",
                    serde_yaml::to_string(&overlay)?
                ));
                let composed: serde_yaml::Value = serde_yaml::from_str(&updated)?;
                ensure!(
                    composed.is_sequence(),
                    "Generated DSH patch is not a sequence"
                );
                self.files("dsh", &base, &DSH)?;
                self.change("dsh", patch, before, updated);
            }
        }
        if !found {
            self.notes
                .push(json!({"target":"dsh","action":"skipped: no DSH profiles detected"}));
        }
        Ok(())
    }

    fn apply(mut self, dry_run: bool) -> Result<Value> {
        let backup_root = self.home.join(".activersi/backups");
        for (target, path, before, after) in self.changes {
            let backup = before.as_ref().map(|bytes| {
                let digest = sha(path.as_os_str().as_encoded_bytes());
                backup_root.join(&digest[..16]).join(format!(
                    "{}-{}",
                    sha(bytes),
                    path.file_name().unwrap_or_default().to_string_lossy()
                ))
            });
            if !dry_run {
                ensure!(
                    original(&path)? == before,
                    "Configuration changed during install: {}",
                    path.display()
                );
                if let (Some(backup), Some(bytes)) = (&backup, &before) {
                    if !backup.exists() {
                        atomic(backup, bytes)?;
                    }
                }
                ensure!(
                    original(&path)? == before,
                    "Configuration changed before write: {}",
                    path.display()
                );
                atomic(&path, &after)?;
            }
            self.notes.push(json!({"target":target,"path":path,"action":match (dry_run,before.is_some()) { (true,true)=>"would update",(true,false)=>"would create",(false,true)=>"updated",(false,false)=>"created" },"backup":backup}));
        }
        Ok(json!({"dry_run":dry_run,"workspace":self.workspace,"actions":self.notes}))
    }
}

pub fn run(workspace: &Path, targets: &str, dry_run: bool, no_mcp: bool) -> Result<Value> {
    let home = PathBuf::from(std::env::var_os("HOME").context("HOME is not configured")?);
    let binary = std::env::current_exe()?;
    let mut plan = Plan {
        home: &home,
        workspace,
        binary,
        changes: Vec::new(),
        notes: Vec::new(),
    };
    let targets = if targets == "all" {
        TARGETS.to_vec()
    } else {
        targets
            .split(',')
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    };
    ensure!(
        targets.iter().all(|target| TARGETS.contains(target)),
        "Unknown installer target; use all, dsh, codex, claude, antigravity, opencode or cursor"
    );
    for target in targets {
        if target == "dsh" {
            plan.dsh()?;
            continue;
        }
        let base = match target {
            "codex" => {
                std::env::var_os("CODEX_HOME").map_or_else(|| home.join(".codex"), PathBuf::from)
            }
            "claude" => std::env::var_os("CLAUDE_CONFIG_DIR")
                .map_or_else(|| home.join(".claude"), PathBuf::from),
            "antigravity" => home.join(".gemini"),
            "opencode" => std::env::var_os("XDG_CONFIG_HOME")
                .map_or_else(|| home.join(".config"), PathBuf::from)
                .join("opencode"),
            "cursor" => home.join(".cursor"),
            _ => unreachable!(),
        };
        let present = base.is_dir();
        plan.files(target, &base.join("skills/active-rsi"), &SKILL)?;
        if no_mcp {
            continue;
        }
        match target {
            "codex" => plan.codex(&base)?,
            "claude" => plan.mcp_json(
                target,
                if std::env::var_os("CLAUDE_CONFIG_DIR").is_some() {
                    base.join(".claude.json")
                } else {
                    home.join(".claude.json")
                },
            )?,
            "opencode" if present => {
                let config = if base.join("opencode.json").exists()
                    || !base.join("opencode.jsonc").exists()
                {
                    base.join("opencode.json")
                } else {
                    base.join("opencode.jsonc")
                };
                if config
                    .extension()
                    .is_some_and(|extension| extension == "jsonc")
                {
                    plan.notes.push(json!({"target":target,"path":config,"action":"preserved JSONC; configure MCP manually"}));
                } else {
                    plan.mcp_json(target, config)?;
                }
            }
            "cursor" if present => plan.mcp_json(target, base.join("mcp.json"))?,
            "cursor" | "opencode" => plan
                .notes
                .push(json!({"target":target,"action":"skill only; client config not detected"})),
            _ => (),
        }
    }
    plan.apply(dry_run)
}
