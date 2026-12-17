# Prompt di Sviluppo: `gsync` CLI

Visto che ormai il lavoro è sempre piu asincrono mi trovo spesso ad usare agent tipo Ambra di meta sul telefono e gli chiedo di committare modifiche semplici che poi devo ri-pullare sul PC questo è lungo e scomodo vorrei renderlo automatico creando questo tool CLI con UI CLI
 
 un tool a riga di comando chiamato **`gsync`** pensato per Windows (eseguibile anche in automatico all'avvio tramite Task Scheduler) per sincronizzare repository locali con GitHub creando snapshot di sicurezza prima di sovrascrivere il lavoro locale.

## Lingua e stile CLI
- Output CLI in stile `git` / `firebase` / `claude`: comandi chiari, output leggibile, codici di uscita non zero in caso di errore, supporto a flag come `--help`, `--json` o `--quiet` dove utile.
- Durante `gsync init`, il prompt interattivo per la scelta della cartella snapshot deve essere **in inglese**, partendo da `C:\` con opzione predefinita `[NEW FOLDER] C:\gitSnapshots\` e navigazione tramite frecce direzionali (`Up`/`Down`, `Enter`, `Backspace`/uscita).
- Se l'esecuzione avviene in un contesto non interattivo (es. Task Scheduler senza TTY), non deve mai restare bloccata su input da tastiera.

## Comandi da implementare
Quelli contenuti in  `./commands.md`

## Requisiti tecnici e architettura
- Linguaggio target: **RUST** (struttura modulare con build system standard , solo CLI, gestione config/JSON, wrapper comandi Git, gestione snapshot e logging).
- Gestisci con attenzione la sicurezza delle stringhe/percorsi su Windows, la validazione dei path e i casi limite (assenza di rete all'avvio, repository non valida, conflitti/modifiche locali, cartelle snapshot mancanti).
- Includi una struttura del progetto chiara, istruzioni di build per Windows, esempi di file di configurazione e test (unitari e/o di integrazione su repository Git temporanee).

## Primo deliverable richiesto
Prima di scrivere tutto il codice in blocco:
1. Proponi l'architettura delle cartelle, le librerie C scelte (e perché) e il formato del file di configurazione/stato.
2. Procedi poi all'implementazione a step incrementali, verificando la compilazione e i test a ogni passaggio.
3. aggiorna la seizione derivable di questo file ad ogni approvazione cambiamento per tenere traccia di cosa fare 

## Decisioni e stato (aggiornato il 2026-12-17)

### Decisioni approvate (interview + sparring)
- Autenticazione: Git Credential Manager, solo HTTPS GitHub. Nessun token nei file di gsync. Un link SSH viene convertito in HTTPS.
- Auth mancante: guida di login e stop con exit code diverso da zero.
- Rete assente all'avvio: attesa iniziale 20 s per wifi/ethernet, 3 tentativi, pausa 5 s. Poi log; exit != 0 in uso manuale, exit 0 in automatico.
- Modifiche locali: snapshot completo, poi reset --hard al remoto. Messaggio esplicito quando scarta modifiche non committate.
- GitHub in sola lettura: nessun commit o push sul remoto.
- Config in %APPDATA%\gsync\ (config.toml, state.json, logs\). Override per test: GSYNC_CONFIG_DIR.
- UI: modulo ui interno su crossterm, stile Firebase/Claude, testi CLI in inglese.
- Dipendenze: clap, serde, toml, serde_json, crossterm.

### Stato passi
- Passo 1 (base progetto + auth + gsync init): fatto. Comandi dichiarati; init funzionante; gli altri stampano "not implemented" ed escono con codice 1.
- Passo 2 (list --s con tabella, list --a, remove, nest): fatto. Decisioni: .gsync-snapshots/ ignorata da git con .git/info/exclude (file locale, non versionato); nest rifiuta se il repo ha file tracciati in .gsync-snapshots/; nest --global lascia i vecchi snapshot dove sono.
- Passo 3 (sync con snapshot, attesa + retry, messaggio modifiche scartate): fatto. Snapshot completo della cartella repo (incluso .git) in <snapshot_dir>/<repo>/<id>/ (globale) o .gsync-snapshots/<id>/ (nest), con meta.json. Ordine sync: controllo remoto, fetch, snapshot, reset --hard. network_retries = tentativi totali (default 3), pausa 5 s. In automatico (--auto o senza TTY): attesa iniziale 20 s, tentativi, silenzioso, log only, exit 0 se fallisce solo la rete. Help: gsync -h con comandi, flag, esempi.
- Passo 10 (release v0.1.1 stabile): versione 0.1.1 in Cargo.toml, tag e release GitHub v0.1.1 (non prerelease, latest) con asset gsync-windows-x64.zip. README con sezione per agent su PC virtuale (Gemini, Amber): l'agent modifica GitHub, gsync porta le modifiche sul PC reale con snapshot di sicurezza. Planning/commands.md con update e -ux.
- Passo 9 (comando update): gsync update scarica l'ultima release GitHub (API latest), prende lo zip Windows, estrae gsync.exe, controlla la versione con --version, sostituisce l'eseguibile in uso (rename in .old). --force reinstalla la stessa versione. Release v0.1.0 ripubblicata con lo zip nuovo.
- Passo 8 (flag -ux): list --s e list --a accettano -ux (anche --ux): con il flag tabella a riquadri, senza flag output semplice a righe.
- Passo 7 (autostart fallback + release): init prova schtasks; se Windows risponde "Accesso negato" crea il collegamento "gsync sync.lnk" nella cartella Startup dell'utente. README e Planning/task-scheduler.md in inglese. Config sul PC: C:\Tools\gsync\gsync.exe, PATH utente aggiornato, snapshot in C:\gitSnapshots, config in %APPDATA%\gsync\config.toml. Release GitHub v0.1.0.
- Passo 6 (esclusioni snapshot + README): fatto. Config: campo snapshot_exclude (default target, node_modules), match per nome a ogni profondita', senza distinzione maiuscole. Usato in snapshot.rs per sync e snapshot pre-restore; progresso e totale file contano solo i file copiati. README.md in italiano con comandi, installazione, config, sync, restore, auth.
- Passo 5 (review + comando globale + autostart + barre di avanzamento): fatto. init aggiunge la cartella di gsync al PATH utente (--add-to-path o domanda) e registra l'attività Task Scheduler "gsync sync" (--autostart / --no-autostart o domanda). sync mostra una barra di avanzamento a 2 righe [repo] - [commit] e N/T ██████▒▒▒▒ durante la copia dello snapshot. Fix review: i prompt non partono piu' con --json; restore rifiuta cartelle non git non vuote; tolto allow(dead_code); sync usa select_repos; tolto input inutilizzato.
- Passo 4 (status, restore, clean, esempio Task Scheduler): fatto. status: sola lettura, mostra locale vs remoto, modifiche, ultimo snapshot, ultimo errore. restore: crea prima uno snapshot di sicurezza "pre-restore", poi copia lo snapshot scelto nel repo; in nest reinserisce .gsync-snapshots/ in .git/info/exclude; senza id elenca (con frecce se terminale) e chiede conferma (default No). clean: con --older-than DAYS elimina gli snapshot più vecchi; senza --older-than elimina solo cartelle incomplete (senza meta.json); conferma default No, --yes per automatico; senza terminale e senza --yes rifiuta. Esempio Task Scheduler in Planning/task-scheduler.md. Tabelle box ASCII a doppia linea (╔═╦╗…) per list --s (4 colonne: REPO, LOCAL PATH, SYNCED COMMIT, LAST SYNC) e list --a (2 colonne: REMOTE, LOCAL).
