//! End-to-end on loopback: a stand-in "WireGuard" on each side, exit, bridge.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use openlag_core::{EngineConfig, ExitSpec, RouteSpec};
use openlag_fwd::{Config, Forwarder};
use openlag_relay::{BridgeConfig, BridgeServer, ExitConfig, ExitServer};
use tokio::net::UdpSocket;

const PSK: &str = "test-psk";

fn local() -> SocketAddr {
    "127.0.0.1:0".parse().unwrap()
}

/// The relay's WireGuard stand-in: echoes every datagram.
async fn echo_server() -> SocketAddr {
    let s = UdpSocket::bind(local()).await.unwrap();
    let addr = s.local_addr().unwrap();
    tokio::spawn(async move {
        let mut buf = vec![0u8; 65536];
        loop {
            if let Ok((n, from)) = s.recv_from(&mut buf).await {
                let _ = s.send_to(&buf[..n], from).await;
            }
        }
    });
    addr
}

async fn exit(allow_dst: Vec<SocketAddr>) -> SocketAddr {
    let server = ExitServer::bind(ExitConfig {
        listen: vec![local()],
        psk: PSK.into(),
        allow_private: false,
        allow_dst,
        reply_data_paths: false,
    })
    .await
    .unwrap();
    let addr = server.local_addrs()[0];
    tokio::spawn(server.run());
    addr
}

async fn bridge(exit: SocketAddr) -> SocketAddr {
    let server = BridgeServer::bind(BridgeConfig {
        listen: vec![local()],
        exit,
    })
    .await
    .unwrap();
    let addr = server.local_addrs()[0];
    tokio::spawn(server.run());
    addr
}

/// Transparent UDP forwarder for one client that counts datagrams going up.
async fn counting_link(target: SocketAddr) -> (SocketAddr, Arc<AtomicU64>) {
    let front = Arc::new(UdpSocket::bind(local()).await.unwrap());
    let back = Arc::new(UdpSocket::bind(local()).await.unwrap());
    let addr = front.local_addr().unwrap();
    let count = Arc::new(AtomicU64::new(0));
    let client: Arc<parking_lot::Mutex<Option<SocketAddr>>> = Arc::default();
    {
        let (front, back, client, count) =
            (front.clone(), back.clone(), client.clone(), count.clone());
        tokio::spawn(async move {
            let mut buf = vec![0u8; 65536];
            loop {
                let Ok((n, from)) = front.recv_from(&mut buf).await else {
                    continue;
                };
                *client.lock() = Some(from);
                count.fetch_add(1, Ordering::Relaxed);
                let _ = back.send_to(&buf[..n], target).await;
            }
        });
    }
    tokio::spawn(async move {
        let mut buf = vec![0u8; 65536];
        loop {
            let Ok((n, _)) = back.recv_from(&mut buf).await else {
                continue;
            };
            let to = *client.lock();
            if let Some(to) = to {
                let _ = front.send_to(&buf[..n], to).await;
            }
        }
    });
    (addr, count)
}

fn route(name: &str, via: SocketAddr) -> RouteSpec {
    RouteSpec {
        name: name.into(),
        via,
        bind: None,
        device: None,
    }
}

fn status_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("openlag-fwd-test-{}-{name}.json", std::process::id()))
}

fn config(target: SocketAddr, routes: Vec<RouteSpec>, status: &str) -> Config {
    Config {
        listen: local(),
        target,
        psk_file: None,
        status_file: Some(status_path(status)),
        status_interval_secs: 1,
        engine: EngineConfig {
            psk: PSK.into(),
            exits: vec![ExitSpec {
                name: "exit".into(),
                routes,
            }],
            proxies: vec![],
            preferred_exit: None,
            proxy_probe_target: None,
            multipath: 2,
            probe_interval_ms: 50,
            switch_margin_ms: 5.0,
            flow_idle_secs: 120,
            idle_probe_interval_ms: None,
            busy_pps: 5,
            busy_hold_secs: 30,
        },
    }
}

/// Starts the forwarder and returns its listen address.
async fn start(cfg: Config) -> SocketAddr {
    let fwd = Forwarder::bind(cfg).await.unwrap();
    let addr = fwd.local_addr().unwrap();
    tokio::spawn(fwd.run());
    addr
}

/// The router's WireGuard stand-in: sends numbered packets, counts the echoes.
async fn exchange(fwd: SocketAddr, n: u32) -> Vec<u32> {
    let wg = UdpSocket::bind(local()).await.unwrap();
    let mut got = Vec::new();
    let mut buf = vec![0u8; 2048];
    for i in 0..n {
        let mut p = i.to_le_bytes().to_vec();
        p.extend_from_slice(&[0x5A; 120]);
        wg.send_to(&p, fwd).await.unwrap();
        tokio::time::sleep(Duration::from_millis(3)).await;
        while let Ok(Ok((len, _))) =
            tokio::time::timeout(Duration::from_millis(1), wg.recv_from(&mut buf)).await
        {
            got.push(u32::from_le_bytes(buf[..4].try_into().unwrap()));
            assert_eq!(len, 124);
        }
    }
    let deadline = Instant::now() + Duration::from_millis(500);
    while let Ok(Ok((_, _))) =
        tokio::time::timeout_at(deadline.into(), wg.recv_from(&mut buf)).await
    {
        got.push(u32::from_le_bytes(buf[..4].try_into().unwrap()));
    }
    got
}

async fn read_status(name: &str) -> serde_json::Value {
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let text = std::fs::read_to_string(status_path(name)).expect("status file");
    serde_json::from_str(&text).unwrap()
}

async fn wait_routes(fwd: SocketAddr, name: &str, active: usize) {
    let _ = fwd;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        tokio::time::sleep(Duration::from_millis(300)).await;
        if let Ok(text) = std::fs::read_to_string(status_path(name))
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
            && v["paths"]
                .as_array()
                .is_some_and(|p| p.iter().filter(|p| p["active"] == true).count() >= active)
        {
            return;
        }
        assert!(Instant::now() < deadline, "routes did not come up");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn carries_wireguard_over_two_routes_without_duplicates() {
    let wg_server = echo_server().await;
    let exit = exit(vec![wg_server]).await;
    let bridge = bridge(exit).await;
    let fwd = start(config(
        wg_server,
        vec![route("direct", exit), route("bridge", bridge)],
        "two-routes",
    ))
    .await;
    wait_routes(fwd, "two-routes", 2).await;

    let mut got = exchange(fwd, 200).await;
    got.sort_unstable();
    let len = got.len();
    got.dedup();
    assert_eq!(got.len(), len, "an answer was delivered twice");
    assert_eq!(got.len(), 200, "lost answers on a lossless path");

    let st = read_status("two-routes").await;
    assert_eq!(st["packets_up"], 200);
    assert_eq!(st["packets_down"], 200);
    assert_eq!(st["not_tunneled"], 0);
    assert_eq!(st["paths"].as_array().unwrap().len(), 2);
    assert!(
        st["flows"][0]["duplicates"].as_u64().unwrap() > 0,
        "both routes should have carried copies"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn exit_only_delivers_to_allowed_destinations() {
    let allowed = echo_server().await;
    let other = echo_server().await;
    let exit = exit(vec![allowed]).await;
    let fwd = start(config(other, vec![route("direct", exit)], "refused")).await;
    wait_routes(fwd, "refused", 1).await;
    assert!(
        exchange(fwd, 20).await.is_empty(),
        "the exit forwarded to a destination outside --allow-dst"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn probes_slowly_while_idle_and_fast_with_traffic() {
    let wg_server = echo_server().await;
    let exit = exit(vec![wg_server]).await;
    let (link, ups) = counting_link(exit).await;
    let mut cfg = config(wg_server, vec![route("counted", link)], "idle");
    cfg.engine.idle_probe_interval_ms = Some(1000);
    cfg.engine.busy_hold_secs = 1;
    let fwd = start(cfg).await;

    // Idle: one probe round per second instead of 20.
    tokio::time::sleep(Duration::from_millis(3100)).await;
    let idle = ups.load(Ordering::Relaxed);
    assert!((3..=5).contains(&idle), "idle probes in 3.1 s: {idle}");
    let st = read_status("idle").await;
    assert_eq!(st["busy"], false);
    assert_eq!(
        st["paths"][0]["alive"], true,
        "a slowly probed route must stay alive"
    );

    // Traffic (~100 packets/s for 2 s) switches to fast probing.
    let before = ups.load(Ordering::Relaxed);
    let got = exchange(fwd, 400).await;
    assert!(got.len() >= 390, "answers during the switch: {}", got.len());
    let probes = ups.load(Ordering::Relaxed) - before - 400;
    assert!(probes >= 15, "probes while busy: {probes}");

    // Back to idle after busy_hold_secs.
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let st = read_status("idle").await;
    assert_eq!(st["busy"], false);
}

/// Three probed routes, one active: how many of them carry answers down?
async fn routes_with_answers(reply_data_paths: bool, name: &str) -> usize {
    let wg_server = echo_server().await;
    let server = ExitServer::bind(ExitConfig {
        listen: vec![local(), local()],
        psk: PSK.into(),
        allow_private: false,
        allow_dst: vec![wg_server],
        reply_data_paths,
    })
    .await
    .unwrap();
    let ports = server.local_addrs();
    tokio::spawn(server.run());
    let bridge = bridge(ports[0]).await;
    let mut cfg = config(
        wg_server,
        vec![
            route("port-a", ports[0]),
            route("port-b", ports[1]),
            route("bridge", bridge),
        ],
        name,
    );
    cfg.engine.multipath = 1;
    let fwd = start(cfg).await;
    wait_routes(fwd, name, 1).await;
    assert_eq!(exchange(fwd, 100).await.len(), 100);
    let st = read_status(name).await;
    st["paths"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["bytes_down"].as_u64().unwrap() > 0)
        .count()
}

#[tokio::test(flavor = "multi_thread")]
async fn reply_data_paths_answers_only_on_active_routes() {
    assert_eq!(
        routes_with_answers(false, "reply-all").await,
        3,
        "by default every probed route carries answers"
    );
    assert_eq!(
        routes_with_answers(true, "reply-data").await,
        1,
        "with --reply-data-paths only the active route carries answers"
    );
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn routes_pinned_to_an_interface() {
    let wg_server = echo_server().await;
    let exit = exit(vec![wg_server]).await;
    let mut lo = route("lo", exit);
    lo.device = Some("lo".into());
    let fwd = start(config(wg_server, vec![lo], "device")).await;
    wait_routes(fwd, "device", 1).await;
    assert_eq!(exchange(fwd, 50).await.len(), 50);
}
