# Dropoff

## 2026-12-21, stopped by Eng.Awni

Done
1- Per-session metrics in src/metrics.rs: every line has chat, session and time, and /new, opening a chat and switching chats start a session
2- Filter picks and autopilot steps are logged in app.rs (chat path) and room_run.rs (room path)
3- /metrics page has a compare table and a per-session timeline
4- Version 0.1.6, new what's new line in src/hq.rs, release exe copied to dist
5- All 161 tests pass

State
1- Not committed, not pushed
2- dist has the new exe, and the old one is dist/Azaro Zwake.old.exe, safe to delete
3- src/hq.rs had a PowerShell encoding accident, it was fixed back to plain UTF-8, check its diff before commit
4- Desk fix was already in the code, nothing changed there
5- The /metrics page was not opened by hand yet

Next
1- Run the app, open /metrics and check the timeline and compare table look right
2- Then decide on commit
