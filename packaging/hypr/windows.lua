-- Notataka windows are opaque: a translucent capture box shows the window
-- behind it through the text you are typing. Same pattern Omarchy uses
-- for its own HUDs.
o.window({ class = "^io.github.erasmus.notataka$" }, {
  tag = "-default-opacity",
})
o.window({ class = "^io.github.erasmus.notataka$" }, {
  opacity = "1 1",
})

-- Notataka capture overlay.
o.window({ class = "^io.github.erasmus.notataka$", title = "^Notataka Capture$" }, {
  float = true,
  size = { 640, 420 },
  center = true,
})

-- Notataka recents panel (left-edge drawer).
o.window({ class = "^io.github.erasmus.notataka$", title = "^Notataka Panel$" }, {
  float = true,
  pin = true,
  size = { 320, "(monitor_h)" },
  move = { 0, 0 },
})

-- Notataka ramble (voice only).
o.window({ class = "^io.github.erasmus.notataka$", title = "^Notataka Ramble$" }, {
  float = true,
  size = { 560, 300 },
  center = true,
})
