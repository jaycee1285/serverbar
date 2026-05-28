# serverbar

Serverbar launches configured commands as transient systemd user services.
Each entry gets a stable unit name, defaulting to `serverbar-<nickname>.service`,
so start/stop/status are delegated to `systemd-run --user` and
`systemctl --user`.

For a quick local install on NixOS:

```sh
./release-local.sh
serverbar-local
```
