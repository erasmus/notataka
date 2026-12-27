o.bind("SUPER + N", "Notataka capture", { launch = "notataka capture", focus = "Notataka Capture" })
o.bind("SUPER + R", "Notataka ramble", { launch = "notataka ramble" })
o.bind("SUPER + SHIFT + ALT + N", "Notataka library", { launch = "notataka", focus = "^Notataka$" })
o.bind("SUPER + ALT + N", "Notataka capture: toggle tiled/floating", function()
  for _, w in ipairs(hl.get_windows()) do
    if w.class == "io.github.erasmus.notataka" and w.title == "Notataka Capture" then
      local win = "address:" .. w.address
      local was_floating = w.floating
      local m = w.monitor
      hl.dispatch(hl.dsp.window.float({ action = was_floating and "off" or "on", window = win }))
      hl.dispatch(hl.dsp.focus({ window = win }))
      if not was_floating and m and m.width then
        -- Re-floating keeps the tile's size and middle; the placement has to
        -- wait a loop for the float to land (as Omarchy's own pop.lua does).
        local mw, mh = math.floor(m.width / m.scale), math.floor(m.height / m.scale)
        if (m.transform or 0) % 2 == 1 then mw, mh = mh, mw end
        local r = m.reserved or {}
        local x = (m.x or 0) + (r.left or 0) + math.floor((mw - (r.left or 0) - (r.right or 0) - 640) / 2)
        local y = (m.y or 0) + (r.top or 0) + math.floor((mh - (r.top or 0) - (r.bottom or 0) - 420) / 2)
        hl.timer(function()
          hl.dispatch(hl.dsp.window.resize({ x = 640, y = 420, relative = false, window = win }))
          hl.dispatch(hl.dsp.window.move({ x = x, y = y, relative = false, window = win }))
        end, { timeout = 1, type = "oneshot" })
      end
      return
    end
  end
end)
