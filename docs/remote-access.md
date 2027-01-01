# Remote access guide

VEYQO runs on your host machine. Agents, model keys, and the database stay
there. A phone or another computer is only a browser client.

The server binds to loopback (`127.0.0.1`) by default. To open the dashboard
from another device, you change the bind address and the access mode.

## Before you start

1. Install VEYQO on the host and run `veyqo init` (or edit your `veyqo.toml`).
2. Set a fixed token so it does not change between restarts:

   ```bash
   export VEYQO_SERVER_TOKEN="$(openssl rand -hex 32)"
   ```

   Keep this value private. Do not put it in a URL, a script, or a commit.
3. Start the server on a reachable address, for example:

   ```bash
   veyqo server start --bind 0.0.0.0
   ```

The server refuses a non-loopback bind while `[server] remote_access` is
`disabled`. Set it to match your network first.

```toml
[server]
enabled = true
bind_address = "0.0.0.0"
port = 7331
remote_access = "local"   # "local" (trusted Wi-Fi) or "private" (VPN / mesh)
```

## Mode A: same Wi-Fi network

Use this on a trusted home or office network.

1. Find the host's local IP address (for example `192.168.1.20`).
2. Set `remote_access = "local"` and start the server with `--bind 0.0.0.0`.
3. Open `http://192.168.1.20:7331` in the phone browser.
4. Sign in with the access token.

HTTP sends the token in clear text on the local network. Use Mode B or put an
HTTPS proxy in front of the server if you do not trust the network.

## Mode B: private remote access (recommended)

Use a private VPN or mesh network such as Tailscale or WireGuard. The API is
then never open to the public internet.

1. Install Tailscale (or WireGuard) on the host and on the phone.
2. Sign both devices in to the same private network.
3. Set `remote_access = "private"`.
4. Start the server with `--bind 0.0.0.0` (or the host's private address).
5. Open the host's private address from the phone, for example
   `http://100.64.0.10:7331`. Tailscale MagicDNS names also work.
6. Sign in with the access token.

Traffic inside the mesh is encrypted. Keep the token secret and sign out on
shared devices.

## Mode C: hosted deployment (advanced)

To reach the dashboard from the public internet, put the server behind an
HTTPS reverse proxy (Caddy, nginx, or a tunnel such as Cloudflare Tunnel).
Terminate TLS at the proxy, forward to `http://127.0.0.1:7331`, and keep the
VEYQO server bound to loopback.

Checklist for a public deployment:

- [ ] HTTPS is on; plain HTTP redirects to HTTPS.
- [ ] The access token is long, random, and stored in a secret manager.
- [ ] `remote_access = "private"` (or a mode you are sure about).
- [ ] Only the proxy port is reachable from outside.
- [ ] The host firewall blocks direct access to port 7331.

The built-in server does not terminate TLS by itself.

## What stays on the host

- Agent processes and workspaces.
- Model provider API keys and environment variables.
- The SQLite database (`.veyqo/veyqo.db`).
- Server logs.

The browser receives run state, events, and reports over the API only.

## Security notes

- Every API call except `GET /api/v1/health` needs the token.
- Browser sign-in sets an HttpOnly, SameSite=Strict cookie for 12 hours. Over
  HTTPS the cookie also gets the `Secure` attribute.
- Five failed sign-in attempts lock the address for 30 seconds.
- Browser writes from another origin are refused, including sign-in and
  sign-out.
- API responses are not cached and carry `nosniff` and `no-referrer` headers.
- The server security policy blocks scripts from other hosts.
- Approve, reject, pause, resume, and cancel are written to the event log.

Read [security-review.md](security-review.md) for the API and sign-in review.

## Stop remote access

Set `remote_access = "disabled"` and `bind_address = "127.0.0.1"` again, then
restart the server (`veyqo server stop`, then `veyqo server start`).

## Troubleshooting

- **The phone cannot connect.** Check that both devices are on the same
  network (Mode A) or the same VPN (Mode B), and that the host firewall
  allows the port.
- **The server refuses to start.** Read the error: a non-loopback bind needs
  `remote_access` other than `disabled`.
- **Sign-in fails.** The token is the one printed at start, or the value of
  `VEYQO_SERVER_TOKEN`. It is not shown again after start.
- **The dashboard loads but shows no runs.** The phone is connected to a
  different VEYQO project. Run the server from the project folder you want.
