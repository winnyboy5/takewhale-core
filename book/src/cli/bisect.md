# takewhale bisect

`bisect` finds the version that broke something, by halving the history each time you test.
You mark versions good or bad, and Takewhale picks the next one to try.

## When to use it

- Something worked in an older version and is broken now.
- You do not know which of many versions caused it.

## Usage

```bash
takewhale bisect start [BAD] [GOOD] [--reset]
takewhale bisect good [COMMIT]
takewhale bisect bad [COMMIT]
takewhale bisect skip [COMMIT]
takewhale bisect reset [COMMIT]
takewhale bisect log
takewhale bisect replay <LOGFILE>
```

Short version ids from `takewhale log --oneline` work everywhere.

## Subcommands

| Subcommand | What it does | Default |
|---|---|---|
| `start [BAD] [GOOD]` | Start a session. `BAD` is a broken version, `GOOD` a working one. | `BAD` is `HEAD` |
| `good [COMMIT]` | Mark a version as working. | the version on disk |
| `bad [COMMIT]` | Mark a version as broken. | the version on disk |
| `skip [COMMIT]` | Skip a version you cannot test. | the version on disk |
| `reset [COMMIT]` | End the session and go back. | where you started |
| `log` | Show the marks made so far. | |
| `replay <LOGFILE>` | Run the marks saved in a log file again. | |

| Flag | What it does | Default |
|---|---|---|
| `--reset` | With `start`: end an open session and start a new one. | off |

The [global options](./README.md#options-every-command-takes) work too.

## How bisect narrows the search

This picture shows one round of the search.

```mermaid
flowchart TD
    S["start: one bad, one good"] --> P["Takewhale puts a middle version on disk"]
    P --> T["You test it"]
    T --> M{"Works?"}
    M -- yes --> G["bisect good"]
    M -- no --> B["bisect bad"]
    G --> D{"One left?"}
    B --> D
    D -- no --> P
    D -- yes --> F["First bad version found"]
    F --> R["bisect reset"]
```

## Find a broken version

1. Start, with the broken version and a version you know worked.

   ```bash
   takewhale bisect start HEAD a1b2c3d
   ```

   ```text
   → Bisect session started

   → Bisecting: 7 revision(s) left to test after this
     Current commit: d4e5f6a

   After testing, mark the commit:
     takewhale bisect good if commit is good
     takewhale bisect bad if commit is bad
     takewhale bisect skip if commit cannot be tested
   ```

2. Test the files now on disk.
3. Mark the result with `takewhale bisect good` or `takewhale bisect bad`.
4. Repeat steps 2 and 3. At the end Takewhale prints:

   ```text
   Bisect complete!

   d4e5f6a is the first bad commit
   ```

5. Go back to where you started.

   ```bash
   takewhale bisect reset
   ```

You can also start with no versions, then mark them:

```bash
takewhale bisect start
takewhale bisect bad HEAD
takewhale bisect good a1b2c3d
```

## Save and replay a session

```bash
takewhale bisect log > bisect.log
takewhale bisect replay bisect.log
```

`replay` skips the `Bisect Log:` header line, blank lines and lines starting with `#`. You can edit the file before you replay it.

## Rules while a session runs

- `start`, `good`, `bad` and `skip` refuse, naming the files, when you edited a tracked file. They also refuse when the next version has a different file at the path of a staged new file.
- `reset` refuses, naming the files, when you edited a tracked file. Undo the edits or copy them elsewhere first.
- `reset` removes files that only existed in a tested version. It keeps your untracked files.
- `commit` refuses during a bisect. Run `bisect reset` first.

The session is stored in `.takewhale/BISECT_STATE`. `bisect reset` deletes it.

## Common errors

| Message | What to do |
|---|---|
| `Bisect already in progress. Use --reset to start a new session or 'takewhale bisect reset' to end it.` | Finish the open session, or run `bisect start --reset`. |
| `No bisect session in progress. Use 'takewhale bisect start' to begin.` | Start a session first. |
| `A bisect is in progress. Finish it first: takewhale bisect reset.` | `commit` waits until you end the session. |

## See also

- [log](./log.md): find version ids.
- [reflog](./reflog.md): see where `HEAD` moved.
- [revert](./revert.md): undo the bad version once found.
