# 0012. Personal copies for Wallpaper Engine

Date 2027-01-01. Status accepted. Adds to [0002](0002-firmware-data-stays-on-the-users-pc.md) and
[0005](0005-wallpaper-engine-as-a-web-wallpaper.md).

## Context

Until now only developers could build the wallpaper for Wallpaper Engine, because the page needs a compiler. People
want it from the app, with their own look and presets, or without the app. The finished folder contains data that
belongs to Sony, and Wallpaper Engine has a button that publishes a folder to the Steam Workshop. Nobody should
upload it by accident, and a copy that gets there anyway should not work.

It would be best to keep the asset pack out of the folder. Wallpaper Engine does not allow that: a page can only read
files of its own folder. That is a safety boundary, and we do not look for a way around it.

## Decision

Build the page and its WebAssembly module with the release. They contain nothing of Sony's, so the programs carry
them, compressed with the LZMS compressor that is part of Windows. `crosswave-export` adds the user's data on their
PC. The app, a setup program of its own and `cargo xtask wallpaper-engine` all use it and write the same folder. A
plain `cargo build` has no page and says so when somebody exports.

Write the present look as the defaults in `project.json`, and the saved presets as further choices of the visualizer.
Wallpaper Engine keeps what people change there in its own files, by the path of the folder. An update therefore
writes to the same folder and replaces all of our files.

Put three locks on the folder:

- **Personal use.** Set visibility to private and use only the tag *Personal copy, do not upload*. Leaving out
  Wallpaper Engine's own tags discourages publishing. These settings cannot prevent every upload.
- **Tied to its place.** The pack is only there in encrypted form. A random key encrypts it. That key is stored
  encrypted with a second one, which comes from the address of the folder and a random number. In another folder the
  second key differs, a check fails, and the page shows a short text that says how to make your own. The address
  itself is stored nowhere, because it can contain the name of the user. The cipher and the check are built from
  HMAC-SHA1, which the firmware reader needs anyway.
- **Not from the Workshop.** The page refuses to start in Steam's folder for Workshop items.

Only change folders that the export has made, which a mark in the page shows. Leave projects with a Workshop ID or
URL alone even if they have the mark. Another folder with our name makes the export choose the next name. Never
follow a link out of the folder.

## Consequences

- The locks stop accidents and plain copies. They do not stop a determined person: this source code says how each of them
  works, and whoever has the folder and knows where it was can open the pack. Uploading is not allowed in any case,
  because the data is Sony's.
- After moving the Steam library, people have to export again. The text on the page says so.
- Wallpaper Engine loses letters such as *ü* in a path on its command line. For such a folder we do not offer to open the
  wallpaper, but say where to find it. The short name that Windows has for the folder would give the page another address.
- The compressed page adds about 220 KB to the app. It is unpacked when somebody exports.
- Wallpaper Engine has one set of defaults for all monitors. Settings of single displays stay in the app.
