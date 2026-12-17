# gsync — Avvio automatico con Task Scheduler (Windows)

## 1. Build release

```bash
cargo build --release
```

L'eseguibile è `target\release\gsync.exe`. Copialo in una cartella stabile, per esempio `C:\Tools\gsync\gsync.exe`.

## 2. Comando da pianificare

```
"C:\Tools\gsync\gsync.exe" sync --auto
```

Con `--auto` gsync:

- aspetta 20 s prima di usare la rete (`startup_delay_seconds`, per dare tempo a wifi/ethernet);
- riprova 3 volte con pausa di 5 s (`network_retries`, `network_retry_delay_seconds`);
- resta silenzioso e scrive solo il log in `%APPDATA%\gsync\logs\gsync.log`;
- esce con codice 0 se l'unico problema è la rete;
- esce con codice 1 per errori di autenticazione, configurazione o repo non trovata.

I valori si cambiano in `%APPDATA%\gsync\config.toml`.

## 2b. Oppure automatico con `gsync init`

`gsync init` in un terminale chiede se aggiungere gsync al PATH utente e se avviare `gsync sync --auto` al logon. In automatico:

```
gsync init --add-to-path --autostart
```

`--no-autostart` salta la domanda. Dopo aver aggiunto il PATH serve un nuovo terminale.

## 3. Creare l'attività da riga di comando

In PowerShell o cmd, come utente normale (senza amministratore):

```
schtasks /Create /TN "gsync sync" /TR "\"C:\Tools\gsync\gsync.exe\" sync --auto" /SC ONLOGON /RL LIMITED /F
```

- `/SC ONLOGON`: parte al login dell'utente. Usa il profilo utente e le credenziali già salvate in Git Credential Manager.
- `/RL LIMITED`: senza privilegi di amministratore.
- Non usare `/RU SYSTEM`: Git Credential Manager e il profilo utente non sarebbero disponibili.

Prova subito l'attività:

```
schtasks /Run /TN "gsync sync"
```

Rimuovere l'attività:

```
schtasks /Delete /TN "gsync sync" /F
```

## 4. Creare l'attività da interfaccia grafica

1. Apri "Utilità di pianificazione" (Task Scheduler).
2. "Crea attività di base" → "All'accesso" → Avanti.
3. Azione: "Avvia programma".
   - Programma: `C:\Tools\gsync\gsync.exe`
   - Argomenti: `sync --auto`
4. Fine. Per provarla: clic destro sull'attività → "Esegui".

## 5. Controlli utili

- Prova manuale, con output colorato e senza attesa iniziale: `gsync sync` oppure `gsync sync <repo>`.
- Leggi il log: `type %APPDATA%\gsync\logs\gsync.log` (in PowerShell: `Get-Content "$env:APPDATA\gsync\logs\gsync.log"`).
- Se la rete parte più lentamente del previsto, aumenta `startup_delay_seconds` in `%APPDATA%\gsync\config.toml`.
- Dopo l'avvio, guarda lo stato: `gsync status`.
