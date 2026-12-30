# Plan

In which order Platter was made ready for others, and why. The findings are in [PROJECT_AUDIT.md](PROJECT_AUDIT.md), what is still open is in [TASKS.md](../TASKS.md).

**The rule for everything:** safety of files first, then no crashes, then missing basics, then the rest. A new feature had to wait as long as a fault of that sort was known.

| Step | What | Why there |
|---|---|---|
| 1 | Read everything, measure, write failing tests for each finding | Without a test that fails, nobody knows whether a fault is gone |
| 2 | F01–F06, F09: ways to lose files | The worst that a file manager can do |
| 3 | F07, F13, F16, F17: crashes, hangs, settings | A crash in the middle of a copy is the second worst |
| 4 | Jobs, conflicts, archives | Missing basics; they needed the safe copying from step 2 |
| 5 | Damaged input, full drive, random use, load | Shows what reading the code does not |
| 6 | Screen readers, contrast, keyboard | Needs a window that no longer changes |
| 7 | Speed measured again | To be sure that safety has not made it slow |
| 8 | Packages, tried on twelve systems | Needs a finished program |
| 9 | Documents, workflows | Describe what is there, not what is planned |

## Decisions

| Decision | Reason |
|---|---|
| Archives are read by Rust libraries in the program, not by `tar` or `7z` | The rules against hostile archives hold for every format, and nothing has to be installed |
| RAR is left to installed programs | There is no free library that can unpack all of it |
| "Replace" goes to the Trash | Slower on small drives, but always possible to undo |
| Three jobs at once | More makes hard disks slower, not faster |
| A failed part ends alone instead of the whole app | A bad picture must not cost a copy that is running |
| Built with glibc 2.28, not musl | musl cannot load the graphics driver of the system, which needs glibc |
| No translation yet | It would touch every view; stability came first. [TRANSLATING.md](TRANSLATING.md) has the way |
