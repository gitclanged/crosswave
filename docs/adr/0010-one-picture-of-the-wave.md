# 0010: One picture of the wave in the README

Date: 2027-01-01. Status: accepted. Makes one exception to [0002](0002-firmware-data-stays-on-the-users-pc.md), which
otherwise stays valid.

## Context

Record 0002 keeps everything of Sony's out of the repository. Somebody who visits the project for the first time wants to
see what it does, and words describe a moving ribbon of light badly. A picture of the settings window would be free of
Sony's work, but it does not show the wallpaper.

Every image that Crosswave draws comes from the textures, colours and shaders in the firmware. None of these files can be
taken out of a finished picture, but the design that it shows is Sony's.

## Decision

The README shows one finished picture, `docs/images/wave.png`, drawn by Crosswave with its default settings and the
colours of August. It is there to show what the program does. The project's license does not cover it, and the README
says so.

Everything else in 0002 stays: no firmware files, textures, tables, shader code or listings, and no pictures of them.

## Consequences

- The picture can be removed without any other change if its owner objects. It stays in the history of the repository
  unless that is rewritten.
- It must not grow into a gallery. Further pictures need a new decision.
- The release files contain no picture.
