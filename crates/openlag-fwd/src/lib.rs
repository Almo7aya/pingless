//! Router side of a relay tunnel: carries one local UDP endpoint over Pingless relays.
//!
//! A program on the router (WireGuard) sends its datagrams to `listen`. Each one goes
//! over the best relay routes (multipath, the first copy wins) to the exit, which
//! hands it to `target`: an address as the exit sees it, such as WireGuard on the
//! relay's loopback. Answers come back the same way and leave `listen` towards the
//! sender.
//!
//! Nothing ever goes direct. With no relay reachable, packets are dropped as on a
//! dead link and WireGuard retries.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use openlag_core::{Downstream, DownstreamFn, Engine, EngineConfig, FlowKey, Snapshot, Upstream};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::net::UdpSocket;
use tracing::{debug, info, warn};

#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    /// Local address the router program sends to. Keep it on loopback.
    pub listen: SocketAddr,
    /// Where the exit delivers, as the exit sees it (e.g. 127.0.0.1:51820). Start the
    /// exit with `--allow-dst` set to this address.
    pub target: SocketAddr,
    /// File holding the pre-shared key, instead of `psk` in this file.
    #[serde(default)]
    pub psk_file: Option<PathBuf>,
    /// JSON status (routes, flow, counters), rewritten every `status_interval_secs`.
    #[serde(default)]
    pub status_file: Option<PathBuf>,
    #[serde(default = "default_status_interval")]
    pub status_interval_secs: u64,
    /// Relays, routes and probing; the same keys as the Pingless client config.
    #[serde(flatten)]
    pub engine: EngineConfig,
}

fn default_status_interval() -> u64 {
    2
}

impl Config {
    /// Reads a TOML config. The key comes from `psk`, `psk_file`, or the OPENLAG_PSK
    /// environment variable (in rising order of precedence).
    pub fn load(path: &Path) -> Result<Config> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        let mut cfg: Config =
            toml::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
        if let Some(f) = &cfg.psk_file {
            cfg.engine.psk = std::fs::read_to_string(f)
                .with_context(|| format!("read {}", f.display()))?
                .trim()
                .to_owned();
        }
        if let Ok(p) = std::env::var("OPENLAG_PSK")
            && !p.is_empty()
        {
            cfg.engine.psk = p;
        }
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<()> {
        self.engine.validate()?;
        anyhow::ensure!(
            self.engine.proxies.is_empty(),
            "openlag-fwd carries relays only, not VPN proxies"
        );
        anyhow::ensure!(!self.engine.exits.is_empty(), "add a relay exit");
        anyhow::ensure!(self.target.port() != 0, "target needs a port");
        Ok(())
    }
}

#[derive(Default)]
struct Counters {
    up: AtomicU64,
    down: AtomicU64,
    down_dropped: AtomicU64,
    not_tunneled: AtomicU64,
}

#[derive(Serialize)]
struct Status {
    version: &'static str,
    /// Unix time of this status.
    ts: u64,
    uptime_s: u64,
    listen: SocketAddr,
    target: SocketAddr,
    /// The local program last heard from (WireGuard's own port).
    peer: Option<SocketAddr>,
    packets_up: u64,
    packets_down: u64,
    /// Answers that could not be handed to the local program (socket buffer full).
    down_dropped: u64,
    /// Packets the engine refused to tunnel (never expected with a relay exit).
    not_tunneled: u64,
    #[serde(flatten)]
    engine: Snapshot,
}

/// A bound forwarder. `bind` first to learn the actual port, then `run`.
pub struct Forwarder {
    cfg: Config,
    socket: Arc<UdpSocket>,
}

impl Forwarder {
    pub async fn bind(cfg: Config) -> Result<Forwarder> {
        cfg.validate()?;
        if !cfg.listen.ip().is_loopback() {
            warn!(
                "listen {} is not on loopback: anyone who reaches it can send into the tunnel",
                cfg.listen
            );
        }
        let socket = UdpSocket::bind(cfg.listen)
            .await
            .with_context(|| format!("bind {}", cfg.listen))?;
        Ok(Forwarder {
            cfg,
            socket: Arc::new(socket),
        })
    }

    pub fn local_addr(&self) -> Result<SocketAddr> {
        Ok(self.socket.local_addr()?)
    }

    /// Runs until the task is dropped.
    pub async fn run(self) -> Result<()> {
        let counters = Arc::new(Counters::default());
        let downstream: DownstreamFn = {
            let socket = self.socket.clone();
            let counters = counters.clone();
            Arc::new(move |d: Downstream<'_>| {
                // Never block the engine: a full buffer drops, as the network would.
                if socket.try_send_to(d.payload, d.key.local).is_ok() {
                    counters.down.fetch_add(1, Ordering::Relaxed);
                } else {
                    counters.down_dropped.fetch_add(1, Ordering::Relaxed);
                }
            })
        };
        let engine = Arc::new(Engine::start(self.cfg.engine.clone(), downstream).await?);
        let listen = self.local_addr()?;
        info!(
            "forwarding {listen} -> {} over {} route(s), multipath {}",
            self.cfg.target,
            self.cfg.engine.exits.iter().map(|e| e.routes.len()).sum::<usize>(),
            self.cfg.engine.multipath
        );

        let peer: Arc<Mutex<Option<SocketAddr>>> = Arc::default();
        let status_task = self.cfg.status_file.clone().map(|path| {
            let (engine, counters, peer) = (engine.clone(), counters.clone(), peer.clone());
            let (target, every) = (
                self.cfg.target,
                Duration::from_secs(self.cfg.status_interval_secs.max(1)),
            );
            tokio::spawn(async move {
                let started = Instant::now();
                loop {
                    let status = Status {
                        version: env!("CARGO_PKG_VERSION"),
                        ts: SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .map(|d| d.as_secs())
                            .unwrap_or(0),
                        uptime_s: started.elapsed().as_secs(),
                        listen,
                        target,
                        peer: *peer.lock(),
                        packets_up: counters.up.load(Ordering::Relaxed),
                        packets_down: counters.down.load(Ordering::Relaxed),
                        down_dropped: counters.down_dropped.load(Ordering::Relaxed),
                        not_tunneled: counters.not_tunneled.load(Ordering::Relaxed),
                        engine: engine.snapshot(),
                    };
                    if let Err(e) = write_status(&path, &status) {
                        debug!("status file {}: {e:#}", path.display());
                    }
                    tokio::time::sleep(every).await;
                }
            })
        });
        let _status_guard = AbortOnDrop(status_task);

        let mut buf = vec![0u8; 65_536];
        loop {
            let (n, from) = match self.socket.recv_from(&mut buf).await {
                Ok(v) => v,
                // ICMP port unreachable after an answer to a stopped WireGuard.
                Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => continue,
                Err(e) => {
                    debug!("recv: {e}");
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    continue;
                }
            };
            {
                let mut p = peer.lock();
                if *p != Some(from) {
                    info!("local peer {from}");
                    *p = Some(from);
                }
            }
            let key = FlowKey {
                local: from,
                remote: self.cfg.target,
            };
            match engine.send_upstream(key, &buf[..n]) {
                Upstream::Tunneled => counters.up.fetch_add(1, Ordering::Relaxed),
                Upstream::Direct => counters.not_tunneled.fetch_add(1, Ordering::Relaxed),
            };
        }
    }
}

struct AbortOnDrop(Option<tokio::task::JoinHandle<()>>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if let Some(t) = &self.0 {
            t.abort();
        }
    }
}

/// Write-then-rename, so readers never see half a file.
fn write_status(path: &Path, status: &Status) -> Result<()> {
    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    std::fs::write(&tmp, serde_json::to_vec(status)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}
