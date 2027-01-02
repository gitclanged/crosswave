# 0011. One picture across displays on a physical desk

Date 2027-01-01. Status accepted. Adds to [0004](0004-direct3d-11-behind-the-desktop-icons.md),
[0006](0006-fixed-steps-any-frame-rate.md) and [0009](0009-fewer-images-without-music.md).

## Context

A portrait display can have more rows and still be almost exactly as tall as its landscape neighbor. Windows
positions their desktops in pixels. A picture stretched across those pixels changes size at the join. Each display
can also show a submitted image at a different time. Drawing separate ribbons leaves visible ends and lets the glow
and trails stop at each edge.

## Decision

Offer one picture in the Windows app, initially off. Let the shared settings govern the picture and keep the separate
choices for a return to individual pictures. The display switches always apply.

Measure a desk in millimeters. Start at the primary screen and attach neighbors along the closest edges in Windows.
Estimate square pixel pitch from EDID and the current resolution. Reject missing dimensions, implausible diagonals
and incompatible proportions. Fall back to Windows' effective DPI. Save changes to each center in millimeters and
the density as a factor of its estimate. This keeps a change of resolution from turning a saved pixel count into
the wrong physical size.

Draw one simulation. Take the bounding rectangle, including the bezels, as the camera frame. Share all intermediate
passes between displays at the same moment. Crop the picture and the sparkle quads only at the last step. This lets
the filters sample across the edges, even through a gap. Limit the wave to the pixel count of the smallest screen
before applying the resolution setting. Even if only that screen wakes, a new wave fits its usual budget.

Keep the independent display clocks. While any display asks for delay, remember the inputs to drawing over the
longest requested interval, retaining a sample on either side of its start. Keep at most about one sample per
millisecond. Draw the nearest one, with separate textures for each delay so that light can keep moving from frame to
frame. A paused clock adds no samples. Release the history when the last delay goes away.

Use temporary full-screen windows with the existing renderer and controls. Let a person line up the real picture,
guides and a sweeping bar at full refresh. Only Done writes the changes.

## Consequences

- Wide desks can lose fine detail in the ribbon. The shared resolution setting can buy it back. Background, glow
  and trails stay continuous. There is no allocation proportional to the empty space between screens.
- Delays cost memory for drawing state and extra sets of drawn textures. Precision depends on the available moments
  and the refreshes of each screen. The bar helps judge a steady difference, but cannot lock the hardware clocks.
- A new arrangement gets fresh estimates. The corrections follow the display id and can be reset in the preview.
  Losing the displays or suspending for a game ends the preview without saving it.
