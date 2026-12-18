# Glide app QA

Status of verification for the integration branch. Automated checks run in this workstream. Manual checks need the
user's Accessibility and Input Monitoring grants, and they have not been run.

## Automated (run on the integration branch)

| Check | Command | Result |
|---|---|---|
| Build | `swift build` (in `app/`) | passes |
| Core tests | `swift test --filter GlideCoreTests` | 87 pass |
| Cloud tests | `swift test --filter GlideCloudTests` | 64 pass |
| App tests | `swift test --filter GlideAppTests` | 33 pass (gate, rules, adapter with fakes) |
| App bundle | `scripts/build-app.sh` | builds and ad-hoc signs `build/Glide.app` |
| Launch | open `build/Glide.app`, wait 7 s, quit with Apple event | stays up, quits cleanly, no crash report |
| Enabled launch | same, with `glide.enabled` true and an empty allowlist | stays up, quits cleanly, reads nothing |
| Privacy guard | `scripts/privacy-check.sh` and `--self-test` | pass |
| Probe | `GlideProbe --tap-seconds 1` | exits 0 and prints metadata only |

Note on the probe: it reported Accessibility and Input Monitoring as granted because the terminal that ran it already has
those grants. Those grants are not Glide's. `build/Glide.app` was not granted anything in this workstream.

## Manual (human-in-the-loop, not run)

Grant Accessibility and Input Monitoring to `build/Glide.app` (ad-hoc signatures may need re-approval after each
rebuild). Add the app to the allowlist, enable Glide, and record one result per app.

| App | Ghost text at caret | Tab accepts | Tab passes when no suggestion | Autocorrect on Space | Secure field silent | Notes |
|---|---|---|---|---|---|---|
| TextEdit | | | | | | |
| Notes | | | | | | |
| Safari (text area) | | | | | | |
| VS Code | | | | | | Electron: AX text may be partial |
| Terminal / iTerm | | | | | | Terminals may expose no AX text |

Also check:
- Enable Glide with no permissions: onboarding shows, and no field is read.
- Cloud: disclosure sheet appears before it turns on. The menu icon changes while a request runs. Turning cloud off stops requests.
- Secure input (a password prompt): suggestions stop, and Tab passes through.
- macOS 27.3: the Accessibility prompts (SPEC section 13).
- Keychain prompts on a signed build (GlideCloud gap).

Record results here. Do not record field text.
