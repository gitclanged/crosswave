# 0008: Own Windows 11 controls, drawn with Direct2D

Date: 2027-01-01. Status: accepted.

## Context

The settings, the icon's menu and setup should look like apps that come with Windows 11. The system's classic controls
(`comctl32`, `ChooseColor`, popup menus) still look like Windows 7 and have no dark theme. Microsoft's own library for the
new look, WinUI 3, needs the Windows App SDK: tens of megabytes beside or inside a program of one megabyte. The XAML
controls that are part of Windows itself no longer follow the current design and need packaging tricks.

## Decision

- `crates/crosswave-ui` draws the few controls that Crosswave needs: navigation, cards, switches, sliders, value fields,
  lists, buttons, menus, dialogs and a colour picker. Sizes, colours and timings follow Microsoft's published design
  values and the WinUI source, which is under the MIT licence.
- It uses what every Windows 10 and 11 has: Direct2D, DirectWrite, DWM for the window's frame and backdrop, and the
  system's symbol font.
- Windows are described as a list of controls for each state, and drawn again when something changes. There are no
  controls with a state of their own, so a window cannot disagree with the settings.
- Every control is visible to screen readers through UI Automation and works with the keyboard. Contrast themes use the
  system's colours only.
- It is not a general library. A control is added when a window needs it.

## Consequences

- The program grows by about 0.3 MB and still has no dependency besides the `windows` bindings.
- Changes of the Windows design have to be followed by hand.
- A test draws every control in every theme and scale, so that changes can be looked at without opening windows.
