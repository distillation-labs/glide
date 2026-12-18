# GlideProbe

Command-line diagnostic for the platform layer. Depends on `GlideAX`, `GlideTap`, and `GlideCore`.

## Usage

```sh
GlideProbe [--show-text] [--tap-seconds N]
```

- Always prints Accessibility trust, Input Monitoring status, and secure-input state.
- Prints the focused app's bundle ID, role, subrole, secure flag, caret rect, and prefix byte count.
  It reads nothing from a secure field, and nothing while secure input is enabled.
- `--show-text` prints the prefix. Local debugging only; off by default. Never log or commit its output.
- `--tap-seconds N` (1-60) runs a passive key tap and prints tab, boundary, and other key counts. It never consumes keys.
- Exits 0 whether or not permissions are granted. Exits 2 on bad arguments.
- The probe ignores the app's allowlist. It is for explicit user commands in a terminal only.

## Known gaps

- The focus report depends on the terminal app exposing AX focus. Some terminals report no focused element.
