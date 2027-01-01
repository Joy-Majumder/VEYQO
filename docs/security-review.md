# Security review: API, sign-in, and approval paths

Date: 2027-01-01

Scope: HTTP API and dashboard server (`veyqo-server`), token sign-in and
sessions, approval and run control routes, model setup routes, and server
startup in `veyqo-cli`.

## Controls checked

- **Loopback by default.** The server binds to `127.0.0.1` unless the owner
  sets `[server] remote_access` to `local`, `private`, or `hosted`. The CLI
  refuses a non-loopback bind while `remote_access = "disabled"`.
- **Authentication.** Every route except `GET /api/v1/health` requires a valid
  session cookie or `Authorization: Bearer <token>`. Token checks use a
  constant-time compare. Session IDs are 122-bit random values stored in
  memory, with 12-hour expiry and revocation on sign-out.
- **Sign-in rate limit.** Five failed attempts lock sign-in for 30 seconds and
  return `429 rate_limited`.
- **Cookie attributes.** The session cookie is `HttpOnly`, `SameSite=Strict`,
  and scoped to `/`. It now adds `Secure` when the request came over HTTPS
  (an `https://` Origin or `X-Forwarded-Proto: https`).
- **CSRF and origin checks.** Browser writes with an `Origin` header must match
  the request `Host`. Sign-in and sign-out now use the same check as the other
  write routes. Requests without `Origin` (scripts with bearer tokens) do not
  carry an ambient browser cookie.
- **Approval and control routes.** Approve, reject, pause, resume, cancel, and
  model test require authentication and pass the origin check. The approval
  route checks the task state before it starts work.
- **Secrets.** Provider API keys stay in the host environment. The API and
  setup view return environment variable names and whether they are set, not
  values. Error messages show HTTP status and a short response body, not keys.
- **CSP and response headers.** Dashboard assets use a strict Content Security
  Policy (`script-src 'self'`, `worker-src 'self'`, `frame-ancestors 'none'`,
  no external hosts). API responses now add `Cache-Control: no-store`,
  `X-Content-Type-Options: nosniff`, and `Referrer-Policy: no-referrer`.
- **Request limits.** Objective text is capped at 10,000 characters. Model
  test prompts are capped at 500 characters with 64 output tokens.

## Changes made

1. Added `Origin` checks to `POST /api/v1/auth/session` and
   `DELETE /api/v1/auth/session`.
2. Added the `Secure` cookie attribute for HTTPS requests (direct or behind a
   reverse proxy).
3. Added `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`, and
   `Referrer-Policy: no-referrer` to all `/api/v1` responses.
4. Added API tests for cross-origin sign-in refusal, Secure cookie on HTTPS,
   logout origin check, and API security headers.

## Residual risks and notes

- The built-in server does not terminate TLS. Use a TLS reverse proxy or a
  private network. Read [remote-access.md](remote-access.md).
- Sign-in lockout is per server process. Restarting the server clears it.
  Failed attempts are not written to the event database.
- `veyqo server stop` reads a PID from `.veyqo/server.json` and calls `kill`.
  It refuses PIDs of 1 or less, but it does not verify the process name. Keep
  the project folder writable only by the owner, as you already must for
  `veyqo.toml` and the workspace.
- `POST /api/v1/setup/test-model` can send one short prompt to the configured
  planner model. It needs the owner token. The base URL comes from
  `veyqo.toml`, not from the request.
- `veyqo.toml` and environment variables are trusted owner input. The harness
  does not sandbox agent CLI processes yet. Use the workspace and OS controls
  you need for untrusted code.
- No multi-user roles exist yet. Every token holder is the owner.

## Tested

Covered by the server API tests and a quick manual review of handlers:

- unauthenticated access to data routes returns `401`;
- cross-origin approve, pause, sign-in, and sign-out return `403`;
- cookie is `HttpOnly`, `SameSite=Strict`, and `Secure` on HTTPS;
- API responses carry `no-store`, `nosniff`, and `no-referrer`;
- setup response exposes env names and set state only.

Not covered: a penetration test, hosted TLS setup, and malicious agent
processes. Add those before a public hosted deployment.
