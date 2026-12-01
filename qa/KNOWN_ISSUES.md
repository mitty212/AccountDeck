# Known issues

## Repeated PDF downloads

On the development Windows machine, a loopback test downloaded the first two PDF attachments but the host process exited with code 0 before a third finished. The same failure was reproduced with the previously published 0.3.0 executable, with fresh test workspaces. Changing PDF filenames and using a minimal valid PDF did not resolve it. The cause is unknown; this update does not claim to fix it.

The conditional-routing integration checks use text/Markdown attachments and pass, including overlapping rules, filename collision handling, reordering, editing, persistence, and a native Save As fallback for unmatched files. A separate six-consecutive-text-download check also completed. These results do not establish reliable repeated PDF downloading or compatibility with every website/file type.

Test artifacts and disposable browser profiles remain in ignored local test directories and are excluded from published archives.
