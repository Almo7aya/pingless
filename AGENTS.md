# AGENTS.md: working on the Pingless fork (openlag-fwd)

This is the handover for an agent picking up the owner's fork of Pingless. Read it before changing anything.
- **What upstream does:** `README.md` describes the Windows app and `docs/design.md` the relay protocol (in Russian). This file doesn't repeat them.
- **What our part does and how it is set up:** `docs/router.md`.
- **What's here:** how the work is done, the owner's rules, where our code lives, where it would run, what was decided and what's open.
- **Machine details:** the router, the relay servers, their addresses, interface names and what runs on them are in **`AGENTS.local.md`**. It is git-ignored and never committed. If it's missing, ask the owner.

## The project in one paragraph

Pingless (formerly OpenLag) is a young, one-developer Windows "ExitLag alternative" written in Rust, licensed MIT or Apache-2.0. It captures the traffic of chosen programs with WinDivert and sends it through VPN subscriptions (xray) or through its own relays. Those relays are `openlag-relay` running as an exit or a bridge; the client seals every packet (ChaCha20-Poly1305) and sends it over the best N routes at once, and the first copy wins.

The owner forked it for one thing: **`openlag-fwd`, a forwarder for a multi-WAN router**, meant to replace engarde on the owner's OpenWrt router.
- **Today:** the owner's game traffic (THE FINALS) can ride WireGuard tunnels to relay servers. engarde carries each tunnel's WireGuard packets over two LTE uplinks at once.
- **openlag-fwd** does the same job with upstream's relay engine. It measures every route, drops dead ones, sends over the best N, and can reach the exit through extra ports or a bridge at another provider.
- WireGuard, policy routing (mwan3), the firewall and the owner's router scripts (netmode) keep working. Only the transport under WireGuard changes.

Why engarde is to be replaced:
- **No health check.** It sends every packet over every interface, always. A path that goes one-way dead (a stale NAT mapping at an uplink) keeps getting traffic, and the relay quietly rides on the other path. The owner's router needs a watchdog (in netmode) that restarts engarde when that happens.
- **Every interface is a path.** It treats every interface with an address as a path, so each new tunnel interface on the router has to be excluded by hand in every engarde config.
- **One way in.** There are no alternative ports into the server and no bridges.

There is one owner. Nothing from this fork is deployed yet (see "Current state").

## Repository and branches

- **`origin`** is the owner's fork, Almo7aya/pingless on GitHub. **It is public.**
- **`upstream`** is Del-Iternenko/pingless.
- **`master`** mirrors upstream. Never commit to it.
- **`router`** holds our work: one commit (`49d71c8`) on top of upstream 1.1.4. Work here.
- The workspace version stays upstream's (1.1.4); we haven't bumped it.

What's ours and what's upstream's:
- **Ours, new:** `crates/openlag-fwd/`, `contrib/openwrt/openlag-fwd.init`, `scripts/build-linux.ps1`, `docs/router.md`, and these agent files.
- **Upstream files we changed (small, additive):**
  - `openlag-core`: config, engine, stats;
  - `openlag-relay`: the exit and its command line;
  - the new struct fields in the GUI and two tests;
  - the README's fork note and crate-table row.
- **Upstream, unchanged:** `openlag-proto`, `openlag-capture`, `openlag-proxy` (apart from one test), `openlag-cli`, `openlag-setup`, the installer scripts and `docs/design.md`.

## Hard rules (the owner's)

1. **The repo is public.** Tracked files never contain any of these:
   - the owner's IP addresses, domains, or SSH users and hosts;
   - interface names from the owner's router;
   - keys, pre-shared keys or passwords.

   Examples use the RFC 5737 documentation ranges, as `fwd.example.toml` does. Machine details belong in `AGENTS.local.md`. Before every commit and push, scan the diff and any new history for the strings listed there ("Strings that must never be published").
2. **Secrets never get printed, logged, committed or copied anywhere.** Only paths may appear in docs. That covers:
   - the relay pre-shared key (`OPENLAG_PSK`, `psk_file`);
   - WireGuard private keys, on the router and on the relay servers.

   On OpenWrt, `uci show network` and `/etc/config/network` print WireGuard private keys. Read single options (`uci get network.<if>.<option>`), never the whole config.
3. **The router deploy is ON HOLD until the owner says so.** The owner's last word on it (2026-12-08) was: "push and hold on applying on the PI for later". Until a new, explicit go-ahead:
   - don't copy openlag-fwd or its init script to the router;
   - don't touch engarde, WireGuard, mwan3, pbr, the firewall or netmode there;
   - don't install or start `openlag-relay` on any relay server, and don't change their WireGuard or firewall.

   Reading is fine: `ls`, `ps`, and `cat`, but not of key files or the network config.
4. **Ask before rebooting anything, and before any WAN check.**
   - Never reboot a router without the owner's OK.
   - WAN checks include `mwan3 interfaces`, `mwan3 use <wan> …`, and pings, curls, mtr runs or speed tests over an uplink.
   - Ask first, every time. Don't chain a check into another command.
5. **Before any restart that touches a relay, make sure no match is running.**
   - **What counts:** engarde, WireGuard and netmode; openlag-fwd and openlag-relay once deployed; the relay servers' limiters and their dashboard collector.
   - **Why:** a transport restart cuts the relay for 1–2 s. A limiter or collector restart resets learned rates and splits a match's record in two.
   - **When:** check right before each restart, not once per batch. How to check is in `AGENTS.local.md`.
6. **Mobile data budget.** Every uplink is LTE. All background measurement together must stay under about **40 MB a day** while nobody plays. That includes the router's probes and tracking, its bots, and openlag-fwd's idle probing.
   - **Cost of a probe:** a probe round costs about 150 bytes per route. That is about 0.9 MB per route per day at `idle_probe_interval_ms = 15000`, and about 2.2 MB per route per hour at 250 ms while playing.
   - **Before go-live:** give the owner the estimate for any config.
   - **Always** use idle probing on the router and `--reply-data-paths` on the exit.
7. **Keep the fork easy to rebase on upstream.**
   - **Small changes:** changes to upstream crates stay small and additive.
   - **Upstream defaults:** new options default to upstream's behaviour (idle probing off, no `allow_dst`, `reply_data_paths` off), so the Windows app works exactly as before.
   - **No reformatting:** upstream isn't rustfmt-clean, so never run `cargo fmt --all`. Run `rustfmt` only on files we own, and in upstream files format your own hunks by hand.
8. **Commits:**
   - Commit on `router` only. Stage explicit paths; never `git add -A`.
   - Subject style, from `git log`: a plain-words summary of the change, for example "Router forwarder (openlag-fwd) for multi-WAN routers". Then a body that lists what changed by area (Engine, Exit, Also), like `49d71c8`.
   - **Push only when the owner asks.** The branch is public, so never force-push it without the owner's OK.
   - Don't open issues or pull requests upstream unless the owner asks.
9. **Ask the owner before anything outward-facing or costly.** That includes:
   - pushing;
   - buying or changing a server;
   - opening firewall ports on a relay server;
   - installing packages on the router or a server.

## Day-to-day workflow

Everything is built on the Windows PC and cross-compiled. Nothing is built on the router or the servers.
- The PC has Rust stable; the default toolchain is `stable-x86_64-pc-windows-gnu`.
- The `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl` targets are installed.

```powershell
.\scripts\build-linux.ps1   # static musl builds of openlag-relay and openlag-fwd -> dist\linux\<bin>-<arch>, prints sizes and sha256
```

- **How it builds:** the script sets `CARGO_FEATURE_PURE=1` (blake3 without C) and links with `rust-lld`, so no cross toolchain is needed.
- **Outputs:** `dist/` and `target/` are git-ignored.
- **Which binary goes where:** the router takes `openlag-fwd-aarch64`; the relay servers take `openlag-relay-x86_64`.

### Tests

Our tests need Linux: `device` uses SO_BINDTODEVICE, and the end-to-end tests use loopback sockets. Cross-compile them on the PC and run them in WSL:

```powershell
$env:CARGO_FEATURE_PURE = '1'
$env:CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER = 'rust-lld'
cargo test --no-run -p openlag-fwd -p openlag-core -p openlag-relay --target x86_64-unknown-linux-musl
```

- **Running them:**
  1. Cargo prints the test executables under `target\x86_64-unknown-linux-musl\debug\deps\`: `fwd-*`, `tunnel-*`, `openlag_core-*` and `openlag_relay-*`.
  2. Copy them into the WSL distro named in `AGENTS.local.md`, `chmod +x` them, and run each one.
- **Expected on `49d71c8`:**
  - `fwd`: 5 passed;
  - `tunnel`: 4 passed;
  - `openlag_core`: 4 passed, 1 ignored;
  - `openlag_relay`: no tests.

  `fwd` and `tunnel` were run three times in a row without a flake.
- **What `fwd` covers:**
  - two routes without duplicate answers;
  - the exit refusing destinations outside `--allow-dst`;
  - idle and fast probing;
  - `--reply-data-paths`;
  - a route pinned to `lo`.
- **Smoke test for release binaries:**
  - `openlag-fwd-x86_64 --version`;
  - `openlag-relay-x86_64 exit --help`;
  - `openlag-fwd --check` with a copy of `fwd.example.toml` without the `psk_file` line, and a throwaway `OPENLAG_PSK`. It should report 6 routes.
- **Not tested yet:** a real WireGuard tunnel through openlag-fwd. WSL's kernel has WireGuard, but the distro has no `wg` tool.
- **Never tried:** running the tests natively on Windows.

### The GUI crate on this PC

- **Build with `-p` only.** The README's `cargo build` and `cargo test --workspace` fail here. The `openlag-gui` build script needs `vendor\xray` and `vendor\WinDivert-2.2.2-A`, which aren't on this PC.
- **New fields need the GUI and tests too.** A field added to `EngineConfig` or `ExitConfig` also has to go into three struct literals: `openlag-gui/src/main.rs`, `openlag-proxy/tests/through_xray.rs` and `openlag-core/tests/tunnel.rs`.
- **To type-check those:**
  1. Create empty placeholder files at these five paths:
     - `vendor\xray\xray.exe`
     - `vendor\xray\LICENSE`
     - `vendor\WinDivert-2.2.2-A\x64\WinDivert.dll`
     - `vendor\WinDivert-2.2.2-A\x64\WinDivert64.sys`
     - `vendor\WinDivert-2.2.2-A\LICENSE`
  2. Run `cargo check -p openlag-gui -p openlag-proxy --tests`.
  3. Delete `vendor\`, and the copied `target\debug\openlag-xray.exe` and `target\debug\WinDivert*`, so no fake runtime files are left for a later real build.

### Deploying (only after the owner's go-ahead)

- **Generic steps:** `docs/router.md`, under "Relay side" and "Router side".
- **The owner's router** needs more wiring than those steps. The checklist is in `AGENTS.local.md`.
- **WireGuard MTU:** openlag-fwd adds 53 bytes per packet. A tunnel moved off engarde (which adds none) must have its WireGuard MTU lowered to 1300 or less, on both ends.
- **Run a trial tunnel beside the engarde one,** not on the same WireGuard peer. WireGuard on the server roams its peer endpoint to whichever transport spoke last, so two transports on one peer would fight over it.

## Where things live

### Our crate (`crates/openlag-fwd`)

| File | What |
|---|---|
| `src/lib.rs` | `Config`, its loading and checks, and the `Forwarder` (details below). |
| `src/main.rs` | The command line: `--config` (default `/etc/openlag/fwd.toml`) and `--check`. It logs to stderr, in plain lines under procd, and stops on SIGTERM or Ctrl-C. |
| `tests/fwd.rs` | End-to-end tests on loopback. A real exit and bridge come from `openlag-relay`; an echo server stands in for WireGuard. |
| `fwd.example.toml` | The documented example config. It uses documentation addresses only. |

How `src/lib.rs` works:
- **`Config` keys:** `listen`, `target`, `psk_file`, `status_file` and `status_interval_secs`. Upstream's engine keys (`exits`, `multipath`, probing) are flattened into the same file.
- **The key:** `load` takes it from `psk`, then `psk_file`, then `OPENLAG_PSK`; the later one wins.
- **Checks:** relays only (no VPN proxies), and at least one exit.
- **`Forwarder`:**
  1. It binds `listen` and starts the engine.
  2. Every datagram from the local program becomes a flow (sender → `target`).
  3. Answers go back with `try_send_to`. A full buffer drops the answer; it never blocks the engine.
  4. The status JSON is written to a temporary file, then renamed into place.

Other files of ours:

| File | What |
|---|---|
| `contrib/openwrt/openlag-fwd.init` | The procd init: one instance per `/etc/openlag/*.toml`, named after the file. It starts at 95 and respawns. It is committed as executable (mode 100755). |
| `scripts/build-linux.ps1` | The static Linux builds (see above). |
| `docs/router.md` | The user docs: the design, a comparison with engarde, relay and router setup, the status file, packet sizes and data cost. |
| `README.md` | Only two parts are ours: the "This fork" note and the `openlag-fwd` row in the crate table. Leave the rest as upstream wrote it. |

### Our changes in upstream crates

| File | What changed |
|---|---|
| `openlag-core/src/config.rs` | New route key `RouteSpec.device`: an interface name, checked to be 1–15 characters. New engine keys: `idle_probe_interval_ms` (default none, which is upstream's behaviour), `busy_pps` (default 5) and `busy_hold_secs` (default 30). |
| `openlag-core/src/engine.rs` | See below. |
| `openlag-core/src/stats.rs` | `DEAD_AFTER` (3 s) is now set per route. While probing is idle it becomes two idle intervals plus 1 s, so one lost slow probe doesn't kill a route. |
| `openlag-core/Cargo.toml` | socket2 with the `all` feature, for `bind_device`. |
| `openlag-relay/src/exit.rs` | See below. |
| `openlag-relay/src/main.rs` | The `--allow-dst` (repeatable) and `--reply-data-paths` flags. |
| `openlag-gui/src/main.rs`, `openlag-core/tests/tunnel.rs`, `openlag-proxy/tests/through_xray.rs` | The new fields, set to upstream's defaults. Nothing else. |

`openlag-core/src/engine.rs`:
- **Pinning:** `open_socket` calls `bind_device`. That is SO_BINDTODEVICE on Linux and Android, and an error elsewhere.
- **Probing:**
  - The engine counts packets going up.
  - Once a second, `probe_loop` turns that count into a rate. With the rate it switches between idle and fast probing (`set_probe_mode`), and it probes at once after a switch.
  - One probe round is `probe_round`.
- **Snapshot:** it gains a `busy` field.

`openlag-relay/src/exit.rs`:
- **`allow_dst`:** the exit delivers only to these exact addresses. When it's set, it replaces the public/private rule.
- **`reply_data_paths`:** the exit answers only over paths that carried data in the last 5 s.
- **Fallback:** when no path was heard from within 5 s, the exit answers on the latest one instead of dropping. Idle clients probe rarely, so this case is normal.

### Upstream pieces we rely on, unchanged

- **`openlag-proto`:** the wire format, ChaCha20-Poly1305 sealing and the duplicate-detection window.
- **`openlag-relay/src/bridge.rs`:** bridges forward sealed datagrams to one exit without decrypting them.
- **Route selection in `openlag-core/src/engine.rs`:**
  - score = srtt + 2 × jitter + 10 ms per % loss;
  - a route must beat the worst active one by `switch_margin_ms` to replace it;
  - a route counts as dead after 3 s without a probe answer.
- **Config `via`** takes an address and port, not a host name.

## Where it would run

| Piece | Where | Binary |
|---|---|---|
| `openlag-fwd` | The owner's OpenWrt router (a Raspberry Pi 4, aarch64), one instance per relay tunnel. WireGuard's peer endpoint points at its `listen` on loopback. | `openlag-fwd-aarch64` |
| `openlag-relay exit` | A relay server (x86_64 Linux), next to its WireGuard server. It runs with `--allow-dst` set to WireGuard on loopback, `--reply-data-paths`, and one or more `--listen` ports. The pre-shared key comes from the environment, through a root-only file. | `openlag-relay-x86_64` |
| `openlag-relay bridge` (optional) | The other relay server, at a different provider, forwarding to the exit. | `openlag-relay-x86_64` |

The paths on the router:
- the binary: `/usr/sbin/openlag-fwd`;
- one config per tunnel: `/etc/openlag/<name>.toml`;
- its pre-shared key: `/etc/openlag/<name>.psk`, mode 600;
- its status: `/var/run/openlag/<name>.json`;
- the init script: `/etc/init.d/openlag-fwd`.

**What runs today.** On the router, checked read-only on 2026-12-14:
- engarde is running, and openlag-fwd isn't. There's one engarde client per relay tunnel, each over two LTE uplinks.
- There are no openlag files on the router.

On the relay servers, from notes and not checked today:
- engarde's server side hands the packets to WireGuard on loopback.
- A limiter on the WireGuard interface helps the game's join flood through. It stays as it is, whichever transport carries the tunnel.

Names and addresses are in `AGENTS.local.md`.

## Decisions to respect

- **Under WireGuard, on the router.** The Windows client was the other option. The router is better:
  - every device behind the router benefits;
  - routes can be pinned to uplinks;
  - everything already built on the WireGuard interfaces keeps working (mwan3, pbr, the firewall, netmode, the server-side limiter).
- **Nothing goes direct.** With no route alive, packets drop and WireGuard retries. There is no fallback to a plain path.
- **`device`, not `bind`.** SO_BINDTODEVICE keeps a route on its uplink in three cases: the uplink's address changes, mwan3 would route it elsewhere, or the uplink is drained from mwan3. It needs root or CAP_NET_RAW.
- **Idle probing** exists for the LTE data budget (rule 6).
  - Routes stay alive for two idle intervals.
  - Traffic over `busy_pps` switches to fast probing for `busy_hold_secs`.
- **`--reply-data-paths`** keeps the download at `multipath` copies. Without it the exit answers over every probed route: six routes means six copies of the download.
- **`--allow-dst`** keeps the exit from being an open relay. It delivers only to WireGuard on loopback.
- **The status is a JSON file,** rewritten atomically, so router scripts can read it with `jsonfilter`.
- **`multipath = 2`** matches what engarde does today over two uplinks.
- **Upstream's defaults stay unchanged,** with one tidy commit on top of upstream (rule 7).
- **The join-flood limiter stays on the server.** A trial with a commercial game VPN on 2026-12-09 showed that a match join's burst must be capped before the LTE bottleneck, which means on a server we control. openlag-fwd doesn't change this.

## Current state (2026-12-14)

- **Branches:**
  - `router` equals `origin/router` at `49d71c8`, "Router forwarder (openlag-fwd) for multi-WAN routers" (2026-12-08). The working tree was clean before these agent files were added.
  - `master` equals `origin/master` and upstream at `c896746` (1.1.4, 2026-10-28). As of today, upstream has no newer commits.
- **Built and tested on 2026-12-08** (see "Tests"). The binaries in `dist\linux` are that build; `AGENTS.local.md` has their hashes.
- **Not deployed anywhere.** The router still runs engarde.
- **The relay setup has changed since the fork:**
  - The Madrid relay, where the trial was planned, was removed on 2026-12-12.
  - A Zurich relay was added on 2026-12-09.
  - The older Marseille relay stays.
  - Both remaining relays run on engarde.
- **The router's game traffic** was set to a direct uplink, not a relay, on 2026-12-14. That's a netmode setting, not this repo's concern.

### Open items

1. **The router deploy is on hold** until the owner says go (rule 3).
2. **The trial plan targets the Zurich server** (the owner's decision, 2026-12-14). It replaces the 2026-12-08 plan, which used the Madrid server, now removed. It is still on hold (item 1):
   1. A second WireGuard interface on the Zurich server, on another port, with an `openlag-relay` exit beside it. The current engarde tunnel to Zurich stays as it is.
   2. A bridge on the Marseille server, for a route through another provider.
   3. openlag-fwd on the router, over the same two uplinks the Zurich engarde tunnel uses. `AGENTS.local.md` lists them.
   4. Compare the two in real matches, then maybe retire engarde.
3. **No live WireGuard test yet.** Before the router, test a tunnel through openlag-fwd and an exit. Either:
   - in WSL, which needs `wireguard-tools` installed in the distro (ask first);
   - or on a server, only with the go-ahead.
4. **MTU.** The router's relay tunnels run an MTU that's fine for engarde but too big for openlag-fwd; the value is in `AGENTS.local.md`. A moved tunnel needs 1300 or less on both ends.
5. **netmode integration hasn't started.** netmode is the owner's set of router scripts, in a separate repo.
   - **The watchdog only understands engarde.** It reads engarde's flows from conntrack and restarts the engarde instance. Leave an openlag-fwd tunnel out of its list: openlag-fwd drops dead routes itself.
   - **Relay status** in netmode could read openlag-fwd's status JSON.
   - **Don't commit in the netmode repo** without the owner.
6. **engarde's exclude lists.** Any new tunnel interface on the router must go into every engarde client's `excludedInterfaces`, or engarde starts sending through it. This was learned the hard way with the Madrid relay.
7. **rustfmt.** Four spots in our hunks differ from rustfmt:
   - `openlag-core/src/config.rs`: the `device` check;
   - `openlag-core/src/engine.rs`: `set_probe_mode`'s log line;
   - `openlag-fwd/src/lib.rs`: the "forwarding" log line;
   - `openlag-fwd/tests/fwd.rs`: `route()`.

   They are cosmetic. Fix them with the next code change.
8. **Upstream sync.** When upstream moves:
   1. Fast-forward `master`.
   2. Bring `router` up to date, with a merge or, with the owner's OK, a rebase (it needs a force push).
   3. Rebuild and rerun the tests.
9. **Data estimate.** Give the owner the daily cost of the trial config (rule 6) before it goes live.

## When unsure

Ask the owner. They prefer a short question to a wrong guess on anything that touches the router, the relay servers or the public repo. For everything else, act, then say plainly what was done and what wasn't.
