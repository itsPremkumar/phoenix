# Delegated access: private full-agent control with Tailscale

Goal: let people you choose use the full Phoenix agent UI and API from their own
devices - without exposing anything to the public internet - and revoke them at
any time.

This is opt-in. Nothing here changes Phoenix's defaults, and the helper scripts
never edit `phoenix.toml`.

## Why Tailscale and not a public link

| | Tailscale serve | Public tunnel |
|---|---|---|
| Reachable by | your tailnet only | anyone with the link |
| URL | stable `https://<machine>.<tailnet>.ts.net` | changes each run |
| `public_url` | set once | must change every run |
| SSE streaming | works | Quick Tunnel does not support SSE |
| Invited person needs | Tailscale account joined to your tailnet | only a browser |

Full agent control means the guest can read and write your workspace, run tools
and spend model credits. That deserves a private network, not a public URL.

## Prerequisites

- Tailscale on this machine: <https://tailscale.com/download/windows>
- A tailnet (free personal plan) with **MagicDNS** and **HTTPS certificates**
  enabled: admin console -> DNS.
- The invited person's device on the same tailnet (invite them, or share this node with
  them from the admin console).

## Step 1 - join the tailnet

```powershell
tailscale up
```

`powershell/runtime/delegated-access.ps1` prints the machine name and the stable
URL once this is done.

## Step 2 - serve Phoenix to the tailnet

```powershell
./powershell/runtime/delegated-access.ps1 -EnableServe
# equivalent to (use the phoenix port from config/endpoints.json; default 8181):
tailscale serve --bg 8181
```

This puts Phoenix on `https://<machine>.<tailnet>.ts.net` with a real
certificate, inside the tailnet only. `tailscale serve status` shows it;
`tailscale serve off` removes it. (Flag syntax differs across Tailscale
versions - `tailscale serve --help` is authoritative for yours.)

## Step 3 - turn on Phoenix auth

`[auth]` is disabled by default. In `phoenix.toml` (a config file tooling must
not edit - apply this yourself):

```toml
[auth]
enabled = true
allow_registration = false
session_ttl_hours = 24
secure_cookies = true
```

Then create the first account (it becomes the owner):

```powershell
phoenix auth init
```

## Step 4 - create one account per person

From your owner account, create an account for them and grant a role:

| Role | Can do |
|---|---|
| `owner` | everything, including user administration - **do not give this away** |
| `admin` | everything operational - the right role for "full agent control" |
| `operator` | run and edit work |
| `viewer` | read only |

Keep `allow_registration = false`. One account per person means you can revoke
one person without disturbing the others.

## Step 5 - set the advertised URL

Browser requests carry an `Origin` header. Phoenix accepts only the local bind
origin, `server.public_url` or `cors_origins`, so set:

```toml
[server]
public_url = "https://<machine>.<tailnet>.ts.net"
```

Restart `phoenix serve` afterwards if the value is not hot-reloaded.

## Step 6 - verify

```powershell
./powershell/runtime/delegated-access.ps1        # no findings when ready
```

Then have them open the URL on a device in the tailnet: the UI should
load, sign-in should work, and a test run should stream normally. Confirm the
account cannot administer users (unless you granted `owner`).

## Step 7 - revoke

```powershell
tailscale serve off
```

Or remove their device from the tailnet (admin console), and disable
their Phoenix account. Both are immediate.

## Troubleshooting

| Symptom | Cause / fix |
|---|---|
| Browser gets `403` on actions | `server.public_url` missing or not matching the URL exactly |
| Sign-in loop | cookies need HTTPS; use the `https://` URL, not a plain HTTP one |
| UI loads but runs do not stream | something between you is buffering SSE; Tailscale serve does not |
| They cannot open the URL | not on the tailnet / not signed in |
| `tailscale serve` says HTTPS not enabled | enable HTTPS certificates in the admin console |

## The helper scripts

```powershell
./powershell/runtime/delegated-access.ps1                    # read-only report
./powershell/runtime/delegated-access.ps1 -EnableServe       # serve to tailnet
./powershell/runtime/delegated-access.ps1 -EnableServe -WhatIf
```

- Reads `phoenix.toml` with `Get-TomlString`; never writes it.
- Port defaults to the Phoenix port in `config/endpoints.json`.
- Refuses to act when Tailscale is missing instead of installing anything.

## What this does not cover

- Public (non-tailnet) access - see `docs/development/KIRI.md` "Sharing a port".
- Production deployment, TLS termination for a public proxy, or an internet
  exposure review. The project treats those as separate threat-reviewed gates.
