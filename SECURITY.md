# Security

## Report a problem

Please use *Report a vulnerability* on the repository's **Security** tab, not a public issue. You should get an answer
within a week. Only the latest release gets fixes.

## What matters most

- **The update file.** Setup reads a large file from an unknown source. A damaged or malicious file must end in an error
  message, never in a crash, a hang, heavy memory use or a file outside the install folder. The parsers are written in
  safe Rust and check every length.
- **The installer.** It works without administrator rights, changes only the current user's settings and deletes only
  files that it created. It refuses a folder in which another program uses the same file names.
- **The export to Wallpaper Engine.** It changes and deletes only files that it made itself, in a folder of its own, and
  follows no links out of it. The wave data in there is encrypted for that folder. This guards against accidents, not
  against an attacker.
- **Other files in the download folder.** All programs load libraries only from the Windows folder.
- **The wallpaper.** It opens no network connection. Apart from its own files it reads the following, and stores or
  sends none of it: the sound that the PC plays and whether a media player is playing (with *React to music*), the
  album art for the current song (with *Album art*), the paths of programs that have a window, and Windows' own list
  of games (with *Suspend while gaming*).

Setup verifies the update file's own checksums. They detect damage, not manipulation, because their keys are public.

## Releases

The programs are not signed with a Windows certificate. Each release has `SHA256SUMS` and a provenance statement from
GitHub Actions: `gh attestation verify crosswave-<version>-windows-setup.exe --repo gitclanged/crosswave`.
