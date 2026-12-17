# gsync — Automatic start with Task Scheduler (Windows)

## 1. Release build

```bash
cargo build --release
```

The executable is `target\release\gsync.exe`. Copy it to a stable folder, for example `C:\Tools\gsync\gsync.exe`.

## 2. Command to schedule

```
"C:\Tools\gsync\gsync.exe" sync --auto
```

With `--auto` gsync:

- waits 20 s before using the network (`startup_delay_seconds`, to give wifi/ethernet time);
- retries 3 times with a 5 s pause (`network_retries`, `network_retry_delay_seconds`);
- stays silent and writes only the log in `%APPDATA%\gsync\logs\gsync.log`;
- exits with 0 if the only problem is the network;
- exits with 1 for authentication, configuration or repository errors.

Change values in `%APPDATA%\gsync\config.toml`.

## 2b. Or automatic with `gsync init`

`gsync init` in a terminal asks to add gsync to the user PATH and to start `gsync sync --auto` at logon. Without a terminal:

```
gsync init --add-to-path --autostart
```

`--no-autostart` skips the question. After a PATH change, open a new terminal.

`init` tries Task Scheduler first. If Windows answers "Access denied" (policy or missing rights), it creates a shortcut `gsync sync.lnk` in the user Startup folder (`%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup`) instead. That method needs no administrator rights. To remove it, delete that shortcut.

## 3. Create the task from the command line

In PowerShell or cmd, as a normal user (no administrator):

```
schtasks /Create /TN "gsync sync" /TR "\"C:\Tools\gsync\gsync.exe\" sync --auto" /SC ONLOGON /RL LIMITED /F
```

- `/SC ONLOGON`: starts at user logon. Uses the user profile and the credentials already stored in Git Credential Manager.
- `/RL LIMITED`: no administrator rights.
- Do not use `/RU SYSTEM`: Git Credential Manager and the user profile would not be available.

Run the task now:

```
schtasks /Run /TN "gsync sync"
```

Remove the task:

```
schtasks /Delete /TN "gsync sync" /F
```

## 4. Create the task from the graphical interface

1. Open "Task Scheduler".
2. "Create Basic Task" → "At logon" → Next.
3. Action: "Start a program".
   - Program: `C:\Tools\gsync\gsync.exe`
   - Arguments: `sync --auto`
4. Finish. To test it: right click on the task → "Run".

## 5. Useful checks

- Manual test, with colored output and no initial wait: `gsync sync` or `gsync sync <repo>`.
- Read the log: `type %APPDATA%\gsync\logs\gsync.log` (PowerShell: `Get-Content "$env:APPDATA\gsync\logs\gsync.log"`).
- If the network starts later than expected, increase `startup_delay_seconds` in `%APPDATA%\gsync\config.toml`.
- After startup, check the state: `gsync status`.
