-- Needs phase 2: rusty.clipboard.set, rusty.config.get, rusty.keys.bind, rusty.settings.get, rusty.theme.register, rusty.theme.set, rusty.time.format, rusty.ui, rusty.notify(text, opts) are not registered yet (docs/MODS.md, 9.0). The file compiles;
-- calls to them fail when they run.
-- Kitchen sink: one small block per API area. Read it from top to bottom.
local ui = rusty.ui
local panel = nil -- the open overlay, if any

-- 1. Settings and read-only config. Mod settings come from [mods.kitchen-sink] in rusty.conf.
local function describe(): string
    return string.format("%s  level %d  font %s pt",
        rusty.settings.get("greeting"),
        rusty.settings.get("level"),
        tostring(rusty.config.get("font.size")))
end

-- 2. Persistent store: how many times the panel was opened, kept across restarts.
local function bump_count(): number
    local n = (rusty.store.get("opened") or 0) + 1
    rusty.store.set("opened", n)
    return n
end

-- 3. Overlay with a widget tree. Ids keep focus and typed text when the tree is updated.
local function panel_root()
    local ratio = rusty.settings.get("ratio")
    local children = {
        ui.Text{ text = rusty.settings.get("greeting"), style = "accent" },
        ui.Row{
            gap = 2,
            children = {
                ui.Text{ text = "Opened " .. tostring(rusty.store.get("opened") or 0) .. " times" },
                ui.Spacer{ size = 1 },
                ui.Text{ text = rusty.time.format("%H:%M"), style = "muted" },
            },
        },
        ui.Progress{
            id = "ratio",
            value = ratio,
            label = string.format("%d%%", math.floor(ratio * 100)),
        },
        ui.List{
            id = "actions",
            height = 4,
            items = {
                { id = "copy", label = "Copy stats", detail = "clipboard" },
                { id = "notify", label = "Send a test notification" },
                { id = "theme", label = "Switch to kitchen-dusk", detail = "theme" },
                { id = "close", label = "Close" },
            },
        },
    }
    if rusty.settings.get("mode") == "full" then
        table.insert(children, ui.Input{ id = "note", placeholder = "Note (logged on Enter)" })
    end
    return ui.Column{ gap = 1, children = children }
end

local function panel_event(ev)
    if ev.type == "activate" and ev.id == "actions" then
        if ev.value == "copy" then
            rusty.clipboard.set(describe())
        elseif ev.value == "notify" then
            rusty.notify("Test from kitchen-sink", { title = "Kitchen sink", level = "info" })
        elseif ev.value == "theme" then
            rusty.theme.set("kitchen-dusk")
        elseif ev.value == "close" and panel then
            panel:close()
        end
    elseif ev.type == "submit" and ev.id == "note" then
        rusty.log("note: " .. ev.value)
    elseif ev.type == "close" then
        panel = nil
    end
end

local function open_panel()
    bump_count()
    if panel ~= nil then
        return
    end
    panel = ui.overlay.open{
        id = "kitchen-panel",
        title = "Kitchen sink",
        width = 64,
        height = 16,
        root = panel_root(),
        on_event = panel_event,
    }
end

-- 4. Status segment: colour and text from settings, click opens the panel.
local function refresh_status()
    ui.status.segment{
        id = "kitchen",
        text = describe(),
        color = rusty.settings.get("accent"),
        align = "right",
        tooltip = "Open the kitchen-sink panel",
        on_click = open_panel,
    }
end

rusty.on("startup", refresh_status)
rusty.on("config_reloaded", refresh_status)

-- 5. Key hook: runs before the terminal sees the key. "consume" swallows it.
--    Here F12 is swallowed (the program in the pane never receives it), and every key is
--    logged when the verbose setting is on.
rusty.on("key", function(ev)
    if rusty.settings.get("verbose") then
        rusty.log("key " .. ev.key .. (if ev.ctrl then " ctrl" else ""))
    end
    if ev.key == "f12" then
        return "consume"
    end
    return nil
end)

-- 6. Key binding. It is refused, with a log line, when [keys] already uses the chord.
rusty.keys.bind("ctrl+alt+k", open_panel)

-- 7. Theme: registered themes join the theme list while this mod is enabled.
rusty.theme.register("kitchen-dusk", {
    background = "#1b1a24",
    foreground = "#e6e1f0",
    cursor = "#e8743b",
    selection = "#3b3650",
    palette = {
        "#1b1a24", "#e06c75", "#98c379", "#e5c07b",
        "#61afef", "#c678dd", "#56b6c2", "#abb2bf",
        "#5c6370", "#ff7b86", "#b0e592", "#f0d58c",
        "#7fc3ff", "#e09cf0", "#7ad8e4", "#e6e1f0",
    },
})

-- 8. Context menu item: shown on right click in every pane.
ui.context_menu.add{
    id = "copy-stats",
    title = "Copy kitchen-sink stats",
    when = "always",
    run = function()
        rusty.clipboard.set(describe() .. "  opened " .. tostring(rusty.store.get("opened") or 0))
    end,
}

-- 9. Cell highlight by regex (alternation) and glyph replacement (display only, one cell).
ui.highlight.add{
    id = "todo",
    pattern = "TODO|FIXME",
    style = { bold = true, fg = "warning" },
}
ui.glyph.replace{ from = 0x2192, text = ">" }

-- 10. Palette entry, with a notification and a log line.
ui.palette.add{
    id = "open-panel",
    title = "Open the panel",
    keywords = "kitchen panel demo",
    run = function()
        open_panel()
        rusty.log("panel opened from the palette", "warn")
    end,
}

rusty.on("startup", function()
    rusty.log("kitchen-sink loaded, API " .. tostring(rusty.api.version()))
end)
