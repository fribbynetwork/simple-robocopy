# Simple Robocopy

**Simple Robocopy** is a free, open-source front-end for Robocopy, the copy tool built into Windows. It is made for
anyone who moves lots of files to a NAS and finds File Explorer too slow.

*[Leggi in italiano](README.it.md)*

Robocopy copies several files at once (`/MT`), skips what is already there and picks up an interrupted job, but it runs
from the command line, with dozens of switches to remember. Simple Robocopy takes care of that: choose a source and a
destination, pick what to do and watch the progress. The program copies nothing by itself, it runs Robocopy for you, and
the exact command is always on screen, so nothing is hidden.

- **Source and destination folders**, network ones too (`\\nas\share\folder`).
- **Modes**: copy, **synchronize**, copy without empty folders, **mirror** (the destination becomes identical to the
  source, deleting) and move. Mirror and move ask for an explicit confirmation: deleted files are gone for good, no
  Recycle Bin. **Synchronize** copies both ways (two Robocopy passes with `/XO`: first source → destination, then
  destination → source) and both sides end up with the latest version of every file, deleting nothing: ideal for keeping
  two computers aligned.
- **Threads from the processor**: by default the program picks them (to a NAS as many as logical processors, between
  8 and 16; between local disks half of them, between 4 and 8). If the NAS answers slowly (a VPN link, for example) it uses more:
  32 from 4 ms up, 64 from 15 ms, because with long delays more files at once are needed to keep the network busy. You
  can always choose from 1 to 128. Robocopy's threads are not tied to the processor cores: they spend their time waiting
  for the disk and the network, so more of them than processors can be used (even 64 on a 16-processor computer).
- **Settings** explained next to each box: retries and wait (Robocopy retries a million times by default, here 2),
  `/FFT` for NAS drives, `/J` for large files, `/Z` restartable, `/COMPRESS` (SMB, Windows 11 and Server 2022 only),
  bandwidth limit, copied attributes (data, NTFS permissions, owner), filters (folders and files to exclude, age and
  size, do not overwrite newer files), skip junctions and a field for other options.
- **Dry run** (`/L`): lists what it would do without copying anything.
- **Destination test**: writes test files to the destination (about 300 MB, in a temporary folder deleted afterwards)
  and measures one large file alone, four large files together and small files with 1 thread (300 files) and with
  more threads (600 files): the program's choice, 64 and 128. It tells where the limit is (a single network stream, the wait for each file or the NAS) and
  suggests how many threads to use.
- **Count before copying** (optional): allows showing percentage, speed and time left. With mirror it also tells how
  many files will be deleted, before asking for confirmation.
- **Live progress**: files copied, bytes, speed, errors, current file, log. Stop button.
- **Check after the copy** (optional): *quick* (makes the listing again: everything must show as equal in size and
  date) or **SHA-256 hash** of the files just copied.
- Saved **profiles**: each copy with its folders and settings.
- **Schedule** with the Windows Task Scheduler (daily, weekly, monthly or every few hours). A scheduled copy runs
  without a window and writes to History.
- **Fast folder delete**: deletes a folder with all its contents using 32-64 threads at once. On a NAS it is much
  faster than File Explorer (which deletes one file at a time and waits for the network on each) and than
  `robocopy /MIR` (tested: with 128 threads it takes as long as with one). It counts the files first and asks for an
  explicit confirmation; it does not use the Recycle Bin. It refuses whole disks, shares and servers, system folders,
  the user's profile and the program's own folder; links (junctions and symlinks) are removed without following them.
- **NAS connections**: user and password for an SMB share. The program connects it before copying. Passwords are
  encrypted with your Windows account (DPAPI): another user or another computer cannot read them. If the NAS is
  already connected in Windows (even as a `Z:` drive) nothing is needed.
- **History** of the copies made and Robocopy's **log** for each.
- The Robocopy command about to run is always visible and can be copied.
- Portable: data lives next to the program. Light, dark or automatic theme. Italian, English, Spanish, French, German and Dutch.

## The hash check

Robocopy already checks that each file was written, but it does not compare contents. The hash check does: it reads
each file just copied **from both the source and the destination** and compares SHA-256 digests (several files at once:
the processor is not the limit, the disk and the network are). So it costs as much as reading again what you copied:
on a gigabit NAS about 100 MB per second, ten minutes for 60 GB. Only the files copied in that run are checked, not the
ones that were already equal. It does not apply to “Move”, because the source is gone. The *quick* check takes a few
seconds instead: it repeats Robocopy's listing and checks that nothing is left to copy.

## Other protocols (SFTP, FTP, NFS, WebDAV)

Robocopy only works with Windows paths: local folders and **SMB** shares, the standard NAS protocol (Synology, QNAP,
TrueNAS, routers with a disk…). SMB is connected directly by the program. For the others Windows must first see them
as a folder: **NFS** with “Client for NFS” (Windows Pro and up), **WebDAV** as a network drive (slow), **SFTP and FTP**
are not possible with Robocopy without a program that shows them as a drive (rclone mount, SSHFS-Win). For SSH there is
also [CmdRack](https://github.com/fribbynetwork/CmdRack), which syncs a folder to a machine without SFTP.

## Good to know

- The bandwidth limit (`/IPG`) cannot be used with threads: Robocopy refuses it. With the limit one file is copied at a
  time and the program says so.
- `/COMPRESS` only exists in the Robocopy of Windows 11 and Windows Server 2022: elsewhere the box is turned off.
- Mirror is not allowed on the root of a disk or share, nor with the destination inside the source (or vice versa).
- A scheduled copy runs only when you are logged in to Windows. If you move the program to another folder, apply the
  schedule again.
- Closing the window during a copy stops it. You can run it again: Robocopy skips what it already copied.
- Robocopy writes a file's line in the log when it starts copying it, not when it ends. The program counts all but the
  last ones (one per thread) as finished: with a few huge files the bar advances in steps, one file at a time.
- Stopping a copy can leave a half-written file per thread (with the full size but today's date). The next copy
  replaces it, because its date does not match the source's.

## If the NAS is slow with many small files

If the destination test shows few files per second (tens) that do not grow with threads while large files do fine,
the limit is in the NAS. A case found in practice (TrueNAS, ZFS): the dataset had `sync=always`, so every operation on
a file (create, write, close) waits for a synchronous write to the log disk, about ten per file: with a log doing 350
writes per second that gives about 30 files per second. `smbd` was almost idle and in state `D` (waiting for disk), the
NAS processors idle, the network empty. The checks are read-only:

```text
zfs list
zfs get sync,acltype,aclmode,atime,compression,xattr POOL/DATASET
zpool iostat -v 2
top
```

`zpool iostat -v 2` during the copy shows whether all writes go to the log disk (`logs`). If `sync` is `always`,
`standard` is enough for a folder of files (data written in the last seconds can be lost in a power cut, but ZFS is not
damaged): it is better to give backups a dataset of their own than to change it for everything. `always` is meant for
virtual machines and databases, not for file copies.

## Update check

Once a day, at startup, the program asks `https://www.daticloud.it/checklast/simple-robocopy` for the number of the
latest version: a small text file that contains only the number. No data is sent: the server sees the IP address and,
in the User-Agent, the program's name and version, as with any request to a website. If there is a newer version a
window offers **Download** (it opens the program's page on daticloud.it, an address written in the program and never
taken from the answer), **Later** or **Skip this version**. To update, put the new executable in place of the old one:
the data next to it is kept. The check can be turned off in Settings, where there is also **Check now**. Scheduled
copies never check.

## Where the data is

Next to the program: `simple-robocopy.json` (profiles, NAS connections with encrypted passwords, settings),
`cronologia.json`, the `registri\` folder (one log per copy, in UTF-16 as Robocopy writes them) and `EBWebView\` (the
web engine).

`finestra.json` remembers the window: size, position and whether it was maximized. Delete it and the program opens with
its initial size again.

## Platforms

Windows 10 and 11 only (Robocopy exists only there). Developed and tested on Windows 10.

## Build

You need [Rust](https://rustup.rs), Node.js and the Visual Studio Build Tools with the C++ workload.

```bash
npm install
npm run build      # portable executable in src-tauri/target/release
npm run bundle     # installer (NSIS)
```

After editing only files under `src/`, touch `src-tauri/src/main.rs` so they are embedded again.

## License

© 2026 [fribbynetwork](https://www.fribbynetwork.net/). GPL-3.0-or-later: see [LICENSE](LICENSE). Robocopy is a Microsoft program included in Windows: this program runs it,
it does not contain it.
