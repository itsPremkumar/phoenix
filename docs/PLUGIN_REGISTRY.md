# The plugin registry

Phoenix's plugin kernel is *linked*: trusted Rust code compiled into the binary. The registry
adds a **package lifecycle** on top of it — browse, search, install, enable, disable and
remove — without turning the host into a code loader.

A registry package is a **declarative** plugin. It carries a manifest and nothing else:

```
examples/plugins/acme-status/
└── phoenix-plugin.json
```

```json
{
  "id": "acme.status",
  "version": "1.0.0",
  "api_version": 1,
  "description": "Report the status of the Acme deployment",
  "capabilities": ["tool.acme_status"],
  "requested_permissions": ["tools.register"],
  "tools": [
    {
      "name": "acme_status",
      "description": "Fetch the Acme deployment status",
      "risk": "external",
      "input_schema": { "type": "object", "properties": {} },
      "kind": "http",
      "url": "https://status.acme.example/api/status",
      "method": "GET"
    }
  ]
}
```

## The lifecycle

```bash
phoenix plugins packages                  # what is installed
phoenix plugins search status             # search by id, description, capability or tool name
phoenix plugins install examples/plugins/acme-status
phoenix plugins enable acme.status        # grants exactly the permissions it declared
phoenix plugins disable acme.status
phoenix plugins remove acme.status
```

An enabled package mounts at the next start of Phoenix. Its tools then appear in the normal
tool registry, so they are discovered, authorised, approved and bounded exactly like a built-in
tool.

## Why declarative

The restriction is the feature:

* **No native code.** A package cannot load a library, so installing one cannot execute
  anything.
* **No install-time execution.** The manifest is data; installing it is a file copy.
* **No self-granting.** A package starts **disabled**. Enabling it grants exactly the
  permissions it declared and nothing more, and the operator can see that list.
* **Bounded behaviour.** A declarative tool's request is checked against the egress guard on
  every call, the response is bounded, and the tool's risk class drives the normal approval
  policy. A declarative `external` tool is above the default auto-approval ceiling, so it
  asks before it runs.
* **Bounded install.** A package may not exceed 8 MiB or 512 files, and it may not contain a
  symlink.

## Where the registry lives

`$PHOENIX_HOME/plugins`, `%APPDATA%\phoenix\plugins`, `~/.config/phoenix/plugins` or
`./.phoenix/plugins`, in that order. The packages live under `packages/<id>/` and the
activation state lives in `registry.json`.

## What is not here

There is no remote registry, no package download and no hot reload. Phoenix installs packages
the operator already has on disk, and a change to the registry takes effect at the next start.
