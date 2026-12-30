# Trying to crash it

30 December 2026, version 0.1.0, on Linux Mint (kernel 7.0, 16 threads, 31 GB). **No crash is known at present. That does not mean that there is none.** The random use looks for lost files too, but it works alone: what goes wrong only if another program changes something at the wrong moment, it had not found.

## Random use

`tests/monkey.rs` opens the real window code and does at random what a person could do: clicks on anything, types, drags, presses shortcuts, opens menus, starts, pauses and stops jobs, closes windows. Another thread changes the same folders meanwhile. It runs in a sandbox with a home folder in memory. In the end it looks for every file that was there at the beginning.

| Round | Actions | Panics | Files missing |
|---|---|---|---|
| 1 | 98,048 | 0 | 0 |
| 2 | 103,250 | 0 | 0 |
| 3 | 45,200 | 0 | 0 |
| 4 | 34,519 | 0 | 0 |
| 5 | 9,250 | 0 | 0 |
| 6 | 89,000 | 0 | 0 |
| **Sum** | **379,267** | **0** | **0** |

Each round had 8 windows and took at most 38 seconds. Rounds end early when so many copies of copies have been made that they are not worth their memory. After the last change it ran three more rounds with other random numbers: 69,961 + 58,750 + 19,031 actions, again without a panic or a missing file. In all: **527,009 actions**. After the first corrections it was 85,502 more, after the second ones 61,743, then 118,800, 64,050 and 118,655, and on the present code 128,637, again without a panic or a missing file.

What random use found before, all fixed: numbers that overflowed with nonsense sizes of pictures, a dialog with a negative width, and progress beyond the end for files with gaps.

**A warning from experience:** an early version of this test had no limit for memory. It used up all memory of the computer it ran on, and the system closed other programs. Since then it runs with a limit of 3 GB, and refuses to start outside of its sandbox.

## Damaged and hostile files

| What | How many | Result |
|---|---|---|
| Pictures of every kind with random bytes changed, or cut off | 400 of each kind | shown or refused |
| A picture that claims 100,000 × 100,000 pixels in a few bytes | 1 | refused, no memory taken |
| Drawings (SVG) that contain themselves or a million elements | 1 each | refused |
| Archives of all formats, cut off or changed | at many places in each | said as damaged; nothing half done |
| 60 GB of zeros in a few MB | 1 | asks before 2 GB are written, within 0.3 s |
| Folders about 2,000 levels deep | 1 | copied and deleted |
| Texts of any encoding, with lines of any length, cut off while read | many | shown |
| Random lines in the settings | 128 | read as far as they make sense |

## Things that fail or hang

| What | Result |
|---|---|
| A part of the app panics on purpose | that picture or job fails, the window goes on |
| Other programs that hang, fail at once, or are missing | stopped after their time; said. Unpacking has no time limit and can be stopped by hand |
| A drive that does not answer | that thread waits, the window goes on, at most 1.2 s late when a path there is typed; closing takes at most 10 s (`tests/hung.rs`) |
| The app is killed in the middle of copying or swapping names, at any step | the next start puts it right (`tests/faults.rs`) |
| No room for another thread | logged, that one thing does not happen |
| No change notifications left (`inotify`) | looks at the folder every 2 seconds |
| The open folder is deleted | said, with a way out |
| A file system of 4 MB, full | everything that needs room says so; deleting still works |

## Panics left in the code

Outside of tests there are two, both in `src/core/kinds.rs`. They check a table that is part of the program, so they would show at the very first start, on the developer's computer.

Any other panic ends the thread it is in and is written to the log with its place in the code, without names of files.
