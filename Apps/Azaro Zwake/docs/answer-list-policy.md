# Answer list policy

What Zwake Main may answer for Eng.Awni without asking him. Anything not listed goes to Eng.Awni. Only Eng.Awni adds a line here.

1- Edits inside the session's own folder: yes.
2- Push to a branch other than main (fix/name, production): yes.
3- Push to main: never. Main changes only through Eng.Awni's pull request.
4- Two sessions on one file: Zwake Main decides the order.
5- A session that failed autopilot 3 times: Zwake Main tries to answer itself, and asks Eng.Awni only when it does not know.
6- Delete anything: Eng.Awni.
7- Anything else: Eng.Awni.

Doors that back this up are in src/doors.rs: the action gate, the plan format check, and the missed ping watch.
