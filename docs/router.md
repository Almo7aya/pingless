# Pingless relays on a router (openlag-fwd)

The Windows client captures a game's packets on the PC. On a router with several
uplinks the better place is the router itself: every device benefits, and the router
can pin each route to its own uplink. `openlag-fwd` does that for one UDP endpoint,
normally a WireGuard tunnel. Policy routing, firewalls and anything else that already
works with the WireGuard interface keep working; only the transport underneath changes.

```
 router                                         relay VPS
 wg (10.77.0.14) ──► openlag-fwd ──┬─ eth2 ──────────────► exit :7000  ──► wg :51820
   endpoint 127.0.0.1:59410        ├─ eth3 ──────────────► exit :47000 ─┘   (loopback)
                                   └─ eth3 ─► bridge (other provider) ─┘
```

Each WireGuard datagram is sealed once and sent over the best `multipath` routes; the
exit keeps the first copy and hands it to `target`. Answers come back over every path
the router was heard on in the last 5 seconds (probes included), or with
`--reply-data-paths` only over the routes that carried data, and the forwarder keeps
the first copy.

## Compared with engarde

| | engarde | openlag-fwd |
|---|---|---|
| Paths | every interface, always | routes you list, the best N by measured score |
| Dead or one-way path | keeps sending into it | dropped after 3 s without probe answers |
| Different ways into the server | no | extra ports, bridges at other providers |
| Encryption of the outer layer | none (WireGuard inside) | ChaCha20-Poly1305 (WireGuard inside) |
| Idle cost | WireGuard keepalives only | plus a probe round per idle interval |

## Relay side

```sh
# The exit, next to WireGuard. --allow-dst limits it to WireGuard on loopback;
# --reply-data-paths answers over the active routes only, not every probed one.
OPENLAG_PSK='long random secret' openlag-relay exit \
  --listen 0.0.0.0:7000 --listen 0.0.0.0:47000 \
  --allow-dst 127.0.0.1:51820 --reply-data-paths

# Optional bridge on another server: forwards without decrypting, to this exit only.
openlag-relay bridge --listen 0.0.0.0:7001 --exit <exit-ip>:7000
```

WireGuard on the relay sees the exit's per-flow socket on loopback as its peer's
endpoint and roams to it, as with any UDP forwarder.

## Router side

1. Copy the static `openlag-fwd` for the router's CPU to `/usr/sbin/`, the key to
   `/etc/openlag/<name>.psk` (mode 600) and a config based on
   `crates/openlag-fwd/fwd.example.toml` to `/etc/openlag/<name>.toml`.
2. Point the WireGuard peer's endpoint at `listen` (e.g. `127.0.0.1:59410`).
3. On OpenWrt install `contrib/openwrt/openlag-fwd.init` as `/etc/init.d/openlag-fwd`.
   It runs one instance per config file.
4. `openlag-fwd --config /etc/openlag/<name>.toml --check` validates a config.

`device` routes use SO_BINDTODEVICE, which needs root (or CAP_NET_RAW). Unlike `bind`
by address, they keep to their uplink when the address changes or when policy routing
(mwan3) would choose another one, including while that uplink is drained.

## Status

With `status_file` set, a JSON file is rewritten every `status_interval_secs`:
`paths` (per route: `srtt_ms`, `jitter_ms`, `loss_pct`, `alive`, `active`, bytes),
`flows`, `busy` (fast probing), `packets_up`, `packets_down`, `peer` and more.
Route changes are logged (`exit madrid: active routes ["wan3", "wan2-bridge"]`).

## Sizes and data

- Outer overhead is 53 bytes per packet on top of WireGuard. Keep the WireGuard MTU at
  or below 1300 on LTE uplinks so the outer datagram stays under ~1420 bytes.
- `multipath = 2` sends the game's traffic twice, as engarde over two uplinks does.
  Without `--reply-data-paths` on the exit, answers come down once per probed route
  (six routes: six copies of the download), so use it on metered uplinks.
- A probe round costs about 150 bytes per route (76 up, 76 down). At
  `probe_interval_ms = 250` that is ~2.2 MB per route per hour while playing; at
  `idle_probe_interval_ms = 15000` about 0.9 MB per route per day while idle.
