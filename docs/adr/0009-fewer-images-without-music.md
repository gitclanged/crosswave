# 0009: Fewer images without music on fast displays

Date: 2027-01-01. Status: accepted. Adds to [0006](0006-fixed-steps-any-frame-rate.md), which stays valid.

## Context

Without a frame limit, a 500 Hz display gets 500 images per second, and each costs the same. On a desktop PC with such a
display and a Radeon RX 7900 XTX, the quiet wave kept the graphics chip busy for 10 % of the time, and Windows needed
another 6 % to put each new image on the screen.

Without music, things move slowly. On a 2560 × 1440 screen, 99 % of the wave moves by less than 73 pixels per second, and
99 % of the sparkles by less than 57. At 500 images per second that is a seventh of a pixel from one image to the next.

## Decision

- While no music moves the wave, a display shows every second, third or later refresh, as long as that leaves at least 120
  images per second: 120 at 240 and 360 Hz, 125 at 500 Hz. Displays below 240 Hz get every image as before.
- Settings that make things move faster raise that number by the same factor (`Settings::pace`, with measured numbers).
- The full rate returns with the first image that reacts to sound. It stays until all effects of the music are over.
- *Save power without music* turns this off. It is on by default. The picture is the console's either way.

## Consequences

- From one image to the next, the wave moves by about half a pixel.
- Everything that an image costs falls together: our drawing, the work of Windows and the driver, and the processor time.
- A sound is noticed up to 8 ms later than at 500 images per second, and only after silence.
- Whether the picture is calm is a question to the scene (`Scene::is_calm`). A new effect of the music has to count there.
