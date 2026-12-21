//! stdio transport: a child process speaking newline-delimited JSON-RPC.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::oneshot;

use super::jsonrpc::{self, Incoming};
use super::{disconnected, timed_out};
use crate::{Error, Result};

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value>>>>>;
const STDERR_LINES: usize = 40;

/// Variables a server may inherit. Everything else (API keys, tokens, ...) is dropped.
const KEEP: &[&str] = &[
    "PATH",
    "HOME",
    "USERPROFILE",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "TEMP",
    "TMP",
    "TMPDIR",
    "LANG",
    "LC_ALL",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "PROGRAMDATA",
    "COMSPEC",
    "PATHEXT",
    "USER",
    "USERNAME",
    "WINDIR",
    "NODE_PATH",
];

fn secret_name(n: &str) -> bool {
    let u = n.to_uppercase();
    ["KEY", "TOKEN", "SECRET", "PASSWORD", "CREDENTIAL"]
        .iter()
        .any(|w| u.contains(w))
}

/// Environment for a server process: an allowlist from the parent, then the server's own `env`
/// (explicitly configured by the user, so secrets there are intentional).
pub fn scrub_env<I: IntoIterator<Item = (String, String)>>(
    parent: I,
    server_env: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = parent
        .into_iter()
        .filter(|(k, _)| KEEP.iter().any(|w| w.eq_ignore_ascii_case(k)) && !secret_name(k))
        .collect();
    out.extend(server_env.iter().map(|(k, v)| (k.clone(), v.clone())));
    out
}

pub(crate) struct StdioConn {
    _child: Mutex<Option<Child>>,
    stdin: Arc<tokio::sync::Mutex<ChildStdin>>,
    pending: Pending,
    alive: Arc<AtomicBool>,
    stderr: Arc<Mutex<VecDeque<String>>>,
    next_id: AtomicU64,
}

impl StdioConn {
    pub fn spawn(command: &str, args: &[String], env: &BTreeMap<String, String>) -> Result<Self> {
        let program = which::which(command).unwrap_or_else(|_| command.into());
        let mut cmd = Command::new(program);
        cmd.args(args)
            .env_clear()
            .envs(scrub_env(std::env::vars(), env))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut child = cmd
            .spawn()
            .map_err(|e| Error::Other(format!("could not start '{command}': {e}")))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| Error::Other("no stdin".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| Error::Other("no stdout".into()))?;
        let stderr = child.stderr.take();

        let stdin = Arc::new(tokio::sync::Mutex::new(stdin));
        let pending: Pending = Arc::default();
        let alive = Arc::new(AtomicBool::new(true));
        let tail: Arc<Mutex<VecDeque<String>>> = Arc::default();

        if let Some(err) = stderr {
            let tail = tail.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(err).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    let mut t = tail.lock();
                    if t.len() >= STDERR_LINES {
                        t.pop_front();
                    }
                    t.push_back(super::log::truncate(&l, 300));
                }
            });
        }
        {
            let (pending, alive, stdin) = (pending.clone(), alive.clone(), stdin.clone());
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
                        continue;
                    };
                    match jsonrpc::classify(&v) {
                        Incoming::Response { id, outcome } => {
                            if let Some(tx) = id.as_u64().and_then(|i| pending.lock().remove(&i)) {
                                let _ = tx.send(outcome);
                            }
                        }
                        Incoming::Request { id, method } => {
                            let reply = jsonrpc::reply_to_server_request(&id, &method);
                            let mut w = stdin.lock().await;
                            let _ = w.write_all(format!("{reply}\n").as_bytes()).await;
                            let _ = w.flush().await;
                        }
                        _ => {}
                    }
                }
                alive.store(false, Ordering::SeqCst);
                let drained: Vec<_> = pending.lock().drain().collect();
                for (_, tx) in drained {
                    let _ = tx.send(Err(disconnected()));
                }
            });
        }
        Ok(Self {
            _child: Mutex::new(Some(child)),
            stdin,
            pending,
            alive,
            stderr: tail,
            next_id: AtomicU64::new(1),
        })
    }

    async fn write(&self, msg: &Value) -> Result<()> {
        if !self.alive.load(Ordering::SeqCst) {
            return Err(disconnected());
        }
        let mut w = self.stdin.lock().await;
        w.write_all(format!("{msg}\n").as_bytes())
            .await
            .map_err(|_| disconnected())?;
        w.flush().await.map_err(|_| disconnected())
    }

    pub async fn request(
        &self,
        method: &str,
        params: Option<Value>,
        timeout: Duration,
    ) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().insert(id, tx);
        if let Err(e) = self.write(&jsonrpc::request(id, method, params)).await {
            self.pending.lock().remove(&id);
            return Err(e);
        }
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err(disconnected()),
            Err(_) => {
                self.pending.lock().remove(&id);
                Err(timed_out(method))
            }
        }
    }

    pub async fn notify(&self, method: &str, params: Option<Value>) -> Result<()> {
        self.write(&jsonrpc::notification(method, params)).await
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }
    pub fn stderr_tail(&self) -> Vec<String> {
        self.stderr.lock().iter().cloned().collect()
    }
    pub async fn close(&self) {
        self.alive.store(false, Ordering::SeqCst);
        let child = self._child.lock().take();
        if let Some(mut c) = child {
            let _ = c.kill().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_is_allowlisted_and_server_env_added() {
        let parent = vec![
            ("PATH".to_string(), "/bin".to_string()),
            ("OPENAI_API_KEY".to_string(), "sk-x".to_string()),
            ("GITHUB_TOKEN".to_string(), "t".to_string()),
            ("RANDOM_VAR".to_string(), "v".to_string()),
            ("HOME".to_string(), "/h".to_string()),
        ];
        let server = BTreeMap::from([("MY_KEY".to_string(), "explicit".to_string())]);
        let e = scrub_env(parent, &server);
        assert_eq!(e.get("PATH").map(String::as_str), Some("/bin"));
        assert!(
            !e.contains_key("OPENAI_API_KEY")
                && !e.contains_key("GITHUB_TOKEN")
                && !e.contains_key("RANDOM_VAR")
        );
        assert_eq!(e.get("MY_KEY").map(String::as_str), Some("explicit"));
    }
}
