# Security

## Report a problem

Please use *Report a vulnerability* on the repository's **Security** tab, not a public issue. You should get an answer
within a week. Only the latest release gets fixes.

## What matters most

- **The update file.** Setup reads a large file from an unknown source. A damaged or malicious file must end in an error
  message, never in a crash, a hang, heavy memory use or a file outside the install folder. The parsers are written in
  safe Rust and check every length.
- **The installer.** It works without administrator rights, changes only the current user's settings and deletes only
  files that it created. It refuses a folder in which another program uses the same file names. In the Start menu it
  replaces a shortcut called "Crosswave".
- **The export to Wallpaper Engine.** It changes and deletes only files that it made itself, in a folder of its own, and
  follows no links out of it. The wave data in there is encrypted for that folder. This guards against accidents, not
  against an attacker.
- **Other files in the download folder.** The programs load the libraries that they need only from the Windows folder, so
  a file next to them is never picked up. File dialogs and graphics drivers bring in what is installed on the PC.
- **The wallpaper.** It opens no network connection. Apart from its own files it reads the following, and stores or
  sends none of it: the sound that the PC plays and whether a media player is playing (with *React to music*), the
  album art for the current song (with *Album art*), the paths of programs that have a window, and Windows' own list
  of games (with *Suspend while gaming*). It also reads the names and sizes of your displays and writes down, only on
  your PC, the name of a display with settings of its own and, in its log, the name of your graphics card.
- **The Android app**, a preview that is not part of the releases. It has no Internet permission. Android's microphone
  permission lets it follow the sound that the phone plays, never the microphone, and notification access lets it read
  the album art and whether a player is paused, never notifications. It saves none of that.

Setup verifies the update file's own checksums. They detect damage, not manipulation, because their keys are public.

## Releases

The programs are not signed with a Windows certificate. Each release has `SHA256SUMS` and a provenance statement from
GitHub Actions: `gh attestation verify crosswave-<version>-windows-setup.exe --repo gitclanged/crosswave`.
