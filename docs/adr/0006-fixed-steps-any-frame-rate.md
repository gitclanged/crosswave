# 0006: Simulate at 60 steps per second, draw at any frame rate

Date: 2027-01-01. Status: accepted.

## Context

The console simulates and draws 60 times per second. Displays today show up to several hundred images per second and have
far more pixels. Simulating with shorter steps would change the motion, because the cloth's behaviour depends on the
step. Simulating and drawing everything for every image would waste power.

## Decision

- The cloth, the lattice and the sparkles always move in steps of 1/60 s. Images in between blend the last two control
  nets of the wave and move the sparkles along their velocity.
- The background and the glow are drawn again only after 26 ms, because they hardly change.
- There is no frame limit by default: the display sets the pace. The app has an optional limit. In Wallpaper Engine, an
  option makes the wallpaper follow the program's own limit.
- The ribbon is drawn at the display's full resolution, or up to four times that in each direction if the user wants.
- No multisampling. The console has none, its softening filter does the work, and it cost a third of the drawing time.

## Consequences

- The motion is the same at every frame rate, down to one image per second. Longer gaps are shortened.
- The wave is shown up to one step (17 ms) late, which nobody can notice in a wallpaper.
- Measured at 2880 × 1800 on a Snapdragon laptop, time per image:

  | | Before | After |
  | --- | ---: | ---: |
  | 60 images per second | 2.52 ms | 1.76 ms |
  | 240 images per second | not measured | 1.34 ms |
  | simulation and pass list at 240 per second | 0.088 ms | 0.048 ms |
