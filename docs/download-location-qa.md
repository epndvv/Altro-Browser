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
