# Download location preference — Windows QA

- Branch: design/altro-system, installed Altro and main unchanged.
- Settings > Downloads > Ask where to save each file; off by default for old stores.
- WebView2 DownloadStarting defers the native download while a Windows Save dialog chooses the full path; cancel creates no entry; choice is recorded by the manager.
- Native build 31 December 2026 12:44 MSK. Real isolated profile + loopback HTTP attachment QA:
  - PASS UI toggle enabled
  - PASS native dialog cancel without a download entry
  - PASS native dialog save to explicit test path, bytes match (23/23), entry completed
  - PASS setting persisted after restarting the application
  - PASS disabling prompts downloaded to standard Downloads, bytes match (23/23), entry completed
- The test files were removed after verification; no installation or release.

## Default folder preference — additional Windows QA

31 December 2026, 13:08 MSK native build; isolated profile test completed at 13:10+ MSK.

- PASS native folder picker cancellation preserves default.
- PASS folder picker selection updates settings.
- PASS automatic download to chosen folder; name collision renamed (1), existing file and new payload verified.
- PASS chosen folder persists after restart.
- PASS per-file save dialog overrides the default.
- PASS reset restores system Downloads, where subsequent download completed and payload matched.

Reproduce with `node scripts/qa-default-folder.mjs` from the worktree after native build. The test creates an isolated profile and uniquely named local fixtures; it cleans up its own downloads. Installed browser and published 1.4.0 remain unchanged.

## Settings typography

31 December 2026, 13:16 MSK: Windows native browser QA completed, with matching browser/settings font family (Segoe UI Variable Text), 17px primary labels and 15px descriptions; no horizontal overflow in dark, light, appearance, 720x520 compact, or vertical-tab layout. Gray palette preserved.
