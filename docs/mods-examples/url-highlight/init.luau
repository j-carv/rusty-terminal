-- Needs phase 2: rusty.open_url, rusty.pane.last_output, rusty.regex.compile, rusty.ui.highlight.add, rusty.ui.palette.add, rusty.notify(text, opts) are not registered yet (docs/MODS.md, 9.0). The file compiles;
-- calls to them fail when they run.
-- Link highlighting. Ctrl+click on a link is still handled by the terminal itself, so this
-- mod only draws the links and adds a palette entry for the last link of the last output.

-- The URL must start with http:// or https:// and must not end with punctuation.
local URL = "https?://[A-Za-z0-9._~:/?#@!$&'*+,;=%-]*[A-Za-z0-9_/#=%-]"

local re, err = rusty.regex.compile(URL)
if re == nil then
    rusty.log("bad URL pattern: " .. tostring(err), "error")
    return
end

rusty.ui.highlight.add{
    id = "links",
    pattern = URL,
    style = { fg = "accent", underline = true },
}

local function last_url(text: string): string?
    local found = nil
    local init = 1
    while true do
        local s, e = re:find(text, init)
        if s == nil then
            break
        end
        found = string.sub(text, s, e)
        init = e + 1
    end
    return found
end

rusty.ui.palette.add{
    id = "open-last-url",
    title = "Open last link from command output",
    keywords = "url link browser",
    run = function()
        local output = rusty.pane.last_output()
        local url = if output then last_url(output) else nil
        if url == nil then
            rusty.notify("No link in the last command output.", { level = "warn" })
        else
            rusty.open_url(url)
        end
    end,
}
