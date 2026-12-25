# Desktop App

The desktop app is a window around the `takewhale` command line.
Use it if you prefer buttons to typed commands. It works on the same repositories as the command line.

> **Note:** The desktop app is a preview in the 0.9.0-rc.1 release candidate.

Each button runs one `takewhale` command, so the results match the command line.
The app sends data only to the remotes and servers you set up yourself.

## Find your way around

The sidebar has four work areas and **Settings**. Each area has a few sections.
The diagram shows the areas and their sections.

```mermaid
flowchart LR
    App[Sidebar] --> F[Files]
    App --> H[History]
    App --> B[Branches]
    App --> T[Team]
    App --> S[Settings]
    F --> F1["All files, Changes"]
    H --> H1["Versions, Compare, Tags"]
    B --> B1["Branches, Merge, Sync, Stash"]
    T --> T1["Locks, Remote files, Server"]
```

| Area | Sections | Use it to |
|---|---|---|
| **Files** | All files, Changes | See your files, choose what to include, and save a version |
| **History** | Versions, Compare, Tags | Browse saved versions, compare two, and name important ones |
| **Branches** | Branches, Merge, Sync, Stash | Work on side lines of work, bring them together, and share |
| **Team** | Locks, Remote files, Server | See file locks, browse a remote, and run or manage a server |
| **Settings** | General, Storage, Maintenance, Security, Advanced tools | Your name, disk use, clean-up, encryption and power tools |

The first four areas show two buttons at the top:

- **Get latest** brings in your team's new versions. It runs `pull`.
- **Send** shares your saved versions. It runs `push`. On a branch that is not on the server yet, it reads **Publish branch**.

With no remote yet, the top bar shows **No remote** and **Publish…**.

### Keyboard shortcuts

| Keys | What it does |
|---|---|
| Ctrl + 1, 2, 3, 4 | Open Files, History, Branches or Team |
| Ctrl + , | Open Settings |
| Alt + 1 to 9 | Open a section of the current page |
| Ctrl + Enter | Save a version, from the Changes message box |
| Ctrl + F | Find a file, on All files |
| Ctrl + O | Open a repository, on the Welcome screen |

Ctrl + 1 to 4, Ctrl + , and Alt + 1 to 9 work only while a repository is open.
Point at a sidebar link, or move to it with Tab, to see its shortcut.
**Settings**, **General** lists them all under **Keyboard shortcuts**.

## Open or create a repository

The **Welcome** screen opens first. It has:

- **Open folder…** to open a folder that is already a repository.
- **Clone…** to copy a repository from a server address. Clone shows progress and has **Cancel clone**.
- **New repository** to start a new repository.
- **Host a server…** to run a server on this computer.
- **Recent repositories**, to reopen one quickly.

Once a repository is open, the menu at the top of the sidebar can open, create or clone another one.

## Files

### All files

**All files** shows every file in your working folder, not only changed ones.
Each file shows if it is unchanged, changed, new or deleted.
Folders show how many files they hold, how many changed, and their total size.

The app watches the folder. When you save a file in another program, the list updates by itself.
Select a file to see its **Details** panel on the right.

If only some folders are on this computer, a note says **Partial copy**. You can change this in Settings.

### Include changes and save a version

The **Changes** section lists only what differs from your last saved version.

1. Tick the box on each change you want in the next version. A ticked change is **included**.
2. Or use **Include all** to include every change. **Exclude all** clears them all.
3. Type a message in the **Save a version** box. Say what changed.
4. Choose **Save version**, or press Ctrl + Enter.

The **Save a version** box shows how many changes are included, a message box, and the save button.
**Save version** stays off until at least one change is included and the message is not empty.

> **Tip:** Nothing is lost when a change is not included. It just stays out of this version.

The message that confirms a save has an **Undo** button. It removes that version, and its changes are included again.
There is no **Undo** for the first version, or when the version was sent straight away.
It goes away when you save again, switch branch, send or open another repository.
If the repository has changed since, or the version may already have been sent, **Undo** changes nothing and tells you so.

More ways to work with changes:

- Select several changes to get **Include selected**, **Exclude selected** and **Discard selected…**.
- To throw away the changes to one file, press the **Discard** button at the end of its row, or press **Delete** on it. The app asks first.
- **Include options**, below the list, hold the other `add` options. For example **Include removed files** and **Preview only**.
- While files are being included, **Stop including** cancels it.

Options such as another author, a date or a sign-off line are only in `takewhale commit`.

### The Details panel

Select a file in Files or Versions to open its **Details** panel. It shows:

- a preview for images, video and audio, also from past versions
- media facts about the file
- the file's lock state, with **Lock this file** or **Unlock**
- **History of this file**

## History

### Versions

**Versions** lists saved versions, newest first, as a graph with branch and tag labels.
Select a version to see the files it changed, or browse every file as it was then.
You can search, and filter by person, message, date and files.

Each version has an **Undo this version** menu:

| Choice | What it does |
|---|---|
| **Undo this version (adds a new one)** | Adds a new version that reverses it. Nothing is deleted |
| **Move branch back here, keep changes ready to save** | Moves the branch back. The later changes stay included |
| **Move branch back here, keep changes in my files** | Moves the branch back. The later changes stay in your files, not included |
| **Discard everything back to here…** | Moves the branch back and overwrites your files. You must tick that you understand unsaved work is lost |

To put back one file, select it in a version and choose **Restore this file…**.
Its unsaved edits are lost.

### Compare

**Compare** lists the files that differ between two versions. It can also compare your working folder with the latest version.
Select a file to see **Before** and **After**. Media files get a slider and a **Properties** table of what differs.

### Tags

**Tags** names a version, such as a delivery. You can tag a version, add a note, check a signature, or delete a tag.
Deleting a tag removes only the name.

## Branches

### Branches

**Branches** lists your branches and how far each is ahead of or behind the server.
You can make a **New branch**, **Switch to** it, **Rename** it, **Protect branch**, or **Delete branch**.
**Get branches from remote** shows branches that are only on the server.

After you switch branch, the success message has an **Undo** button that switches back.
There is none after a forced switch, or when you were not on a branch or were on a branch with no versions.

### Merge

**Merge** brings another branch's work into the branch you are on.

1. Choose the branch under **Merge this branch**.
2. Choose what happens **When files clash**:
   - **Ask me about each conflicting file** (`recursive`)
   - **Keep my version of every conflict** (`ours`)
   - **Keep their version of every conflict** (`theirs`)
3. Choose **Start merge**.
4. If files conflict, they are listed. Choose your version or theirs for each one.
5. Choose **Finish merge**.

**Cancel merge** throws away your choices and puts your files back as they were.
See [Merging Media Files](./merging-media.md).

### Sync

**Sync** shares work through a remote. A remote is a server copy of your repository.

| Button | Command | What it does |
|---|---|---|
| **Fetch** | `fetch` | Checks what is new, without changing your files |
| **Get latest** | `pull` | Brings in your team's new versions |
| **Send** | `push` | Shares your saved versions |

Ahead and behind counts are unknown until you fetch.
Use **Add remote** to add one. Its access token is saved in your system keychain, not in the repository's files.
If this computer has no keychain, the remote is not added, and the app shows an error.

### Stash

**Stash** sets your unsaved changes aside, so you can switch tasks.
Tick files to set aside only those. With nothing ticked, all changes are set aside.

- **Apply** brings changes back and keeps the entry.
- **Pop** brings them back and removes the entry.
- **Drop** removes one entry.
- **Remove all** deletes every entry for good.

## Team

### Lock a file

A lock tells your team you are editing a file, so nobody else changes it at the same time.
Locks need a shared server. Add one under Sync first.

1. Select the file in **Files**.
2. In its **Details** panel, choose **Lock this file**.
3. When you are done and have sent your work, choose **Unlock** in the same place.

### Locks

**Locks** lists the locks on the server. Use **Whose locks** to show **All**, **Mine** or **Others**.

- **Unlock** releases your own lock.
- **Force unlock…** releases someone else's lock. They may lose unsaved work. It needs permission to manage the repository.

To lock a file, use its Details panel, as above. The Locks page has no box for typing a path.

### Remote files

**Remote files** lets you browse a remote at a chosen version, without cloning.
Select a file to preview it. **Download to…** saves one file, and you can cancel it.
To get everything, clone from Welcome.

### Server

**Server** runs and manages a Takewhale server. It works without an open repository.
You can also connect to a server someone else runs.

#### Run a server on this computer

1. Open **Team**, then **Server**. Choose **New local server…**.
2. Give it a **Name** and choose a **Server folder**. The folder holds the server's data. It must be empty and not inside a repository.
3. Fill in the first admin account: username, email and password.
4. Under **Storage**, choose where the server keeps its files:
   - **Local disk**: inside the server folder. This is the default.
   - **Amazon S3 or MinIO**: bucket, access key ID and secret key. For MinIO, also give the endpoint, for example `http://localhost:9000`. The bucket must already exist.
   - **Google Cloud**: bucket and project. Add a service account key file, or leave it empty to use your Google sign-in.
   - **Azure Blob**: container, storage account and account key. Azure support is in preview.
5. Optional: choose **Test connection**. The app writes, reads and deletes a small test file.
6. Choose **Set up and start**.

Secrets you type reach the server program on its standard input only. They never go on a command line or in a log.

The server listens on this computer only. To let others on your network use it, stop it and tick **Let other computers on my network connect**. Sign-in is then always required.
**Stop server…** shuts it down. The app only stops servers it started, and stops them when you quit.

#### More than one local server

You can list up to 3 local servers. Each one has its own name, folder, storage and port.

- **New local server…** makes another one.
- **Add server folder…** lists a folder that already holds a server. It must have a `takewhale-server.toml`.
- **Find servers on this computer** looks for servers on 127.0.0.1, ports 3000-3099 and 8080-8099.
- **Remove server…** gives two choices:
  - **Remove from list** keeps every file.
  - **Remove and delete its data** deletes the settings, accounts, API keys and log in the server folder. You must type the server's name. Data in a cloud bucket, or outside the folder, is never deleted.

> **Warning:** Stop the server before you remove it. A server started outside the app must be stopped where it was started.

#### Server tabs

| Tab | Use it to |
|---|---|
| **Overview** | See the address to share, the server log and your account |
| **People** | Add people, change roles, reset passwords, turn accounts off or on |
| **Access** | Give or remove access to a repository |
| **API keys** | Make keys for scripts and CI |
| **Repositories** | Create a repository, or delete one by typing its name |

Managing people and repositories needs the admin role on that server.

## Settings

| Section | What it holds |
|---|---|
| **General** | Theme, row density, **Keyboard shortcuts**, **Your name on saved versions**, **Command line**, **Local servers**, **Keep only some files on disk**, and **All settings** |
| **Storage** | How much space your versions use, and how much is saved |
| **Maintenance** | **Clean up storage**, **Check integrity** and **Verify repository** |
| **Security** | Sign in to a server, and encryption for this repository |
| **Advanced tools** | Rebase, cherry-pick, bisect and the undo log (reflog) |

Notes on each section:

- **General**: the name and email you save here are for this repository. A user-wide name, from `~/.takewhaleconfig`, is shown below them. The repository's own name wins.
- **General**: **Row density** is **Comfortable** unless you change it. Comfortable uses 15 px body text and 14 px small text. **Compact** uses 14 px and 13 px.
- **General**: under **All settings**, tick **Show config keys** to see the key and environment variable behind each setting.
- **General**: **Add takewhale to PATH**, under **Command line**, lets terminals find `takewhale`.
- **Storage**: sizes use decimal units (GB, MB). The command line shows GiB and MiB.
- **Maintenance**: **Clean up now…** removes data no version needs, and asks first. Removed data cannot be recovered.
- **Security**: **Turn on encryption…** works only before the first version is saved. It shows a one-time recovery code. The dialog stays open until you tick **I saved it**.
- **Advanced tools** has four tools:
  - **Replay onto a branch (rebase)**
  - **Copy a version (cherry-pick)**
  - **Find the break (bisect)**
  - **Undo log (reflog)**, with **Restore to here…**

Many actions have **More options**. It shows the other command line options in plain words, with the flag name in small text.

### Unlock an encrypted repository

When an action needs the passphrase, the app asks once. It keeps the passphrase in memory for that repository, for this session.

- The sidebar shows **Unlock with passphrase…** and **Lock encryption**.
- **Lock now** in Security also forgets the passphrase.
- Switching repositories or closing the app forgets it too.

The passphrase goes to `takewhale` on standard input only. It is never on a command line or in a log.

## Watch long actions

Clone, fetch, pull, push, including files and switching branches show in the **Activity** drawer. You can keep working meanwhile.
To open the drawer, choose **Activity** at the bottom of the sidebar. A number on it shows how many jobs are running.
After a sync, the label shows when you last synced. A failed job in the drawer may have a **Retry** button.
The top bar shows bytes, speed and time left for push, pull and fetch.

- **Cancel** works for clone, fetch, pull, push and single-file downloads. Run the action again to continue.
- Actions that change a repository run one at a time, in order. Views that only read keep working.

After a save, the app may run `gc --auto` in the background. See [takewhale gc](../cli/gc.md).

## Fix an error

A failed action shows a message that says what to do. Some messages have a button:

| Button | When you see it | What it does |
|---|---|---|
| **Set name and email** | Your name and email are not set | Saves them user-wide and tries again |
| **Publish branch** | The branch is not on the server yet | Sends the branch and links it to the server |
| **Add remote** | The repository has no remote yet | Opens Sync |
| **Change port…** | The server's port is already in use | Asks for another port |
| **Retry** | The action can be run again | Runs it again |

If the app cannot find its bundled `takewhale` program, it says so on the first action (`cli_not_found`).
To see full output, run the same step in a terminal. The app also writes a log file.

## Install the app

Release builds are on the project's GitHub releases page, under `desktop-v*` tags.

| System | File |
|---|---|
| Windows | NSIS installer (`.exe`) and MSI installer (`.msi`) |
| macOS | disk image (`.dmg`) |
| Linux | `.deb` package and AppImage |

Each build includes `takewhale` and `takewhale-server`. The app only uses its own `takewhale`. It never searches your `PATH`.

To use `takewhale` in a terminal:

- **Windows installers:** the install folder is added to your user PATH. Open a new terminal afterwards. The NSIS installer also warns if an older `takewhale.exe` on your PATH would run first.
- **Linux `.deb`:** installs `/usr/bin/takewhale`.
- **macOS and AppImage:** choose **Add takewhale to PATH** in Settings. On macOS, move the app to `/Applications` first.

> **Warning:** These builds are not code-signed yet. Your system warns the first time you open them.

- **Windows:** SmartScreen says "Windows protected your PC". Choose **More info**, then **Run anyway**.
- **macOS:** right-click the app and choose **Open**, or allow it in System Settings, Privacy & Security.
- **Linux:** make the AppImage executable with `chmod +x`, or install the `.deb`.

Only install builds from the project's GitHub releases.

Developers can point the app at other builds with `TAKEWHALE_DESKTOP_CLI`, `TAKEWHALE_DESKTOP_SERVER` and `TAKEWHALE_DESKTOP_SERVER_DIR`. See [Environment Variables](../reference/environment.md).
