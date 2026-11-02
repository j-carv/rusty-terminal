-- Needs phase 2: rusty.settings.get, rusty.theme.set, rusty.time.now, rusty.timer.every are not registered yet (docs/MODS.md, 9.0). The file compiles;
-- calls to them fail when they run.
-- Switches the colour theme by the local hour.
-- rusty.theme.set is a session override: rusty.conf keeps its own [colors] theme, and a
-- config reload clears the override. This mod then applies the scheduled theme again.

local current: string? = nil

local function wanted_theme(hour: number): string
    local start = rusty.settings.get("day_start")
    local stop = rusty.settings.get("day_end")
    local daytime
    if start <= stop then
        daytime = hour >= start and hour < stop
    else
        -- the day wraps past midnight, for example 22 to 6
        daytime = hour >= start or hour < stop
    end
    if daytime then
        return rusty.settings.get("day_theme")
    end
    return rusty.settings.get("night_theme")
end

local function check()
    local name = wanted_theme(rusty.time.now().hour)
    if name ~= current and rusty.theme.set(name) then
        current = name
    end
end

rusty.on("startup", check)

rusty.on("config_reloaded", function()
    current = nil
    check()
end)

-- One check a minute. While the window is unfocused the API pauses this timer, and it
-- fires once when the window gets focus again.
rusty.timer.every(60000, check)
