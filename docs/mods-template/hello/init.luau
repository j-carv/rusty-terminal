-- hello: the starter mod for Rusty.
--
-- What it does:
--   * writes a line to %LOCALAPPDATA%\Rusty\mods.log when a tab opens;
--   * counts the tabs in its own store, so the count survives a restart;
--   * shows a notice every tenth tab.
--
-- It uses only functions the host registers today (docs/MODDING.md, section 5).
-- Save this file while Rusty runs and the mod reloads by itself.

-- rusty.mod.info() returns this mod's name, version, folder and API level.
local info = rusty.mod.info()
rusty.log("loaded " .. info.name .. " " .. info.version .. ", api " .. rusty.api.version())

-- Runs when the mod loads, and again after each reload.
rusty.on("startup", function()
    local count = rusty.store.get("tabs") or 0
    rusty.log("startup: " .. count .. " tabs counted so far")
end)

-- Runs for every tab the user opens. ev.tab is the number of the new tab.
rusty.on("tab_opened", function(ev)
    local count = (rusty.store.get("tabs") or 0) + 1
    rusty.store.set("tabs", count)
    rusty.log("tab " .. ev.tab .. " opened, " .. count .. " in total")

    if count % 10 == 0 then
        rusty.notify(count .. " tabs opened so far")
    end
end)
