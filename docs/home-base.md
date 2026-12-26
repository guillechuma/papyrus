# The home base's server

How to set one up is in the [README](../README.md#home-base). This is how it works.

`papyrus-cli serve` listens only on the machine's Tailscale address, found with `tailscale ip -4` when
it starts, on port 7420 (`--port` changes it). It answers only devices that belong to the same
Tailscale user as the machine. Requests from web pages are refused, and so is any name for the
machine other than its Tailscale name or address. `--address 127.0.0.1` runs it for this machine
alone, to try it. Nothing about your tailnet is stored in Papyrus.

A device's setting (`home_base` in its settings file) is the machine's Tailscale name, `name:port` or
a URL. With it set, these commands go through the home base too: `add`, `import`, `read`, `retry`,
`reread`, `mark`, `feed`, `ask` and `compare`.

## Updating

Update the home base first, then the devices. In the other order nothing is lost: an edit the home
base is too old to know waits on the device, which says so, and goes once the home base is updated.
A library that a newer Papyrus has changed in a way an older one would get wrong is not opened by
the older one, which asks to be updated.

## Requests

```
GET  /v1/status?since=N&run=ID   version, reader, queue, latest change, whether a backup was put back
GET  /v1/changes?since=N          records changed after N, as they are now (sync pull)
POST /v1/ops                      {"ops": [...], "ids": [...]}: a device's edits and requests (sync push)
GET  /v1/files/<path>             a paper's PDF, text or figure (ETag: its content hash)
PUT  /v1/pdfs/<key>               the PDF for a paper; POST /v1/pdfs?name=… adds a new one
PUT  /v1/reading                  {"harness", "model", "effort", "show_figures"}: how it reads from now on
GET  /v1/queue                    what is being read and what waits
GET  /v1/papers                   which papers it has (key, DOI, PDF hash)
GET  /v1/backup                   every file, for a backup; …/library.db and …/file?path= give them
POST /v1/import                   a .papyrus file: papers from a library that joins
POST /v1/ask, /v1/compare         start a question or comparison; GET /v1/jobs/<id> for it
```
