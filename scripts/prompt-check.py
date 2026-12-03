#!/usr/bin/env python3
"""Static checks for shell/rusty-init.ps1 (there is no PowerShell in the Linux container).

Run with:  python3 -I scripts/prompt-check.py            (checks the repository files)
           python3 -I scripts/prompt-check.py --self-test (checks the checker itself)

What is verified:
  * the script is ASCII only or starts with a UTF-8 BOM (Windows PowerShell 5.1 reads BOM-less files as ANSI);
  * strict mode is enabled;
  * braces, brackets, parentheses and quotes balance (a small PowerShell tokenizer: comments, here-strings,
    single and double quoted strings, `$(...)` sub-expressions inside double quotes);
  * no COM and nothing that prints at startup (no Write-Host / Write-Output / echo);
  * every `rusty-prompt` subcommand and flag the script uses exists in prompt/src/cli.rs;
  * the OSC sequences the script writes are exactly the documented ones (script header and docs/PROMPT.md);
  * every RUSTY_* environment variable the code reads is documented in the header, and vice versa;
  * the settings shortcuts exist: the `rconfig` function (it runs rusty-config) and the PSReadLine Enter
    handler that turns a lone `/config` into `rconfig` (docs/CONFIG-TUI.md).
"""
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SCRIPT = os.path.join(ROOT, "shell", "rusty-init.ps1")
CLI = os.path.join(ROOT, "prompt", "src", "cli.rs")
DOC = os.path.join(ROOT, "docs", "PROMPT.md")

# OSC sequences as documented (the script writes them through __Rusty_Osc with a BEL terminator).
DOCUMENTED_OSC = ["133;A", "133;B", "133;C", "133;D;", '9;9;"', "7;file://"]


class Problem(Exception):
    pass


def tokenize(text):
    """Returns a list of problems found while matching delimiters and quotes."""
    problems = []
    stack = []  # (char, line)
    pairs = {")": "(", "]": "[", "}": "{"}
    i, line, n = 0, 1, len(text)

    def sub_expression(i, line):
        """Inside a double-quoted string at `$(`: scans code until the matching `)`. Returns (i, line)."""
        depth = 1
        while i < n and depth:
            c = text[i]
            if c == "\n":
                line += 1
            if c == "(":
                depth += 1
            elif c == ")":
                depth -= 1
            elif c == "'":
                i, line = single(i, line)
                continue
            elif c == '"':
                i, line = double(i, line)
                continue
            i += 1
        return i, line

    def single(i, line):
        start = line
        i += 1
        while i < n:
            if text[i] == "\n":
                line += 1
            if text[i] == "'":
                if i + 1 < n and text[i + 1] == "'":
                    i += 2
                    continue
                return i + 1, line
            i += 1
        problems.append(f"line {start}: unterminated single-quoted string")
        return i, line

    def double(i, line):
        start = line
        i += 1
        while i < n:
            c = text[i]
            if c == "\n":
                line += 1
            if c == "`":
                i += 2
                continue
            if c == '"':
                if i + 1 < n and text[i + 1] == '"':
                    i += 2
                    continue
                return i + 1, line
            if c == "$" and i + 1 < n and text[i + 1] == "(":
                i, line = sub_expression(i + 2, line)
                continue
            i += 1
        problems.append(f"line {start}: unterminated double-quoted string")
        return i, line

    while i < n:
        c = text[i]
        if c == "\n":
            line += 1
            i += 1
        elif c == "#":
            while i < n and text[i] != "\n":
                i += 1
        elif c == "<" and text.startswith("<#", i):
            end = text.find("#>", i + 2)
            if end < 0:
                problems.append(f"line {line}: unterminated block comment")
                break
            line += text.count("\n", i, end)
            i = end + 2
        elif c == "@" and i + 1 < n and text[i + 1] in "'\"" and re.match(r"@['\"]\s*\n", text[i:]):
            quote = text[i + 1]
            end = text.find("\n" + quote + "@", i)
            if end < 0:
                problems.append(f"line {line}: unterminated here-string")
                break
            line += text.count("\n", i, end + 1)
            i = end + 3
        elif c == "'":
            i, line = single(i, line)
        elif c == '"':
            i, line = double(i, line)
        elif c == "`":
            i += 2
        elif c in "([{":
            stack.append((c, line))
            i += 1
        elif c in ")]}":
            if not stack or stack[-1][0] != pairs[c]:
                problems.append(f"line {line}: unmatched `{c}`")
            else:
                stack.pop()
            i += 1
        else:
            i += 1
    for ch, ln in stack:
        problems.append(f"line {ln}: `{ch}` is never closed")
    return problems


def header(text):
    """The leading comment block."""
    out = []
    for l in text.splitlines():
        if l.startswith("#") or not l.strip():
            out.append(l)
        else:
            break
    return "\n".join(out)


def cli_commands_and_flags(cli_text):
    commands = set(re.findall(r'Some\("([a-z]+)"(?: \| "[^"]+")*\)\s*=>', cli_text))
    flags = set(re.findall(r'"(--[a-z-]+)"\s*(?:\||=>)', cli_text))
    return commands, flags


def check_config_integration(text):
    """The `rconfig` function and the Enter handler for `/config` (docs/CONFIG-TUI.md)."""
    problems = []
    code = "\n".join(l for l in text.splitlines() if not l.lstrip().startswith("#"))
    if not re.search(r"function\s+global:rconfig\b", code):
        problems.append("the function rconfig is missing")
    elif "rusty-config" not in code:
        problems.append("rconfig does not run rusty-config")
    # A boolean third argument to ReadLine becomes CancellationToken(canceled = true) on PSReadLine 2.1: the
    # read returns at once and the prompt repeats forever. The status overload is asked for by its types.
    if re.search(r"ReadLine\([^()]*,\s*\$lastOk\s*\)", code):
        problems.append("ReadLine gets a bare $lastOk: PSReadLine 2.1 reads it as a cancelled token (cast it to [Nullable[bool]] behind a GetMethod check)")
    if "GetMethod('ReadLine'" not in code:
        problems.append("the ReadLine overload with the last status is not looked up by its parameter types")
    handler = re.search(r"Set-PSReadLineKeyHandler\s+-Chord\s+Enter\b.*?AcceptLine\(\)", code, flags=re.S)
    if not handler:
        problems.append("the PSReadLine Enter handler is missing")
    else:
        body = handler.group(0)
        if "-eq '/config'" not in body or "Insert('rconfig')" not in body:
            problems.append("the Enter handler does not turn a lone /config into rconfig")
        if "RevertLine()" not in body:
            problems.append("the Enter handler must clear the typed line before inserting rconfig")
    return problems


def check_script(text, raw, cli_text, doc_text):
    problems = []
    # 1. encoding
    if not raw.startswith(b"\xef\xbb\xbf"):
        bad = [i for i, b in enumerate(raw) if b > 127]
        if bad:
            problems.append(f"non-ASCII byte at offset {bad[0]} and no UTF-8 BOM (Windows PowerShell 5.1 would misread it)")
    # 2. strict mode
    if not re.search(r"Set-StrictMode\s+-Version\s+[23](\.0)?", text):
        problems.append("strict mode is not enabled (Set-StrictMode -Version 2.0)")
    # 3. delimiters and quotes
    problems += tokenize(text)
    # 4. no COM, silent at startup
    for pattern, what in [
        (r"-ComObject", "COM object"),
        (r"WScript\.|Scripting\.FileSystemObject|CreateObject\(", "COM automation"),
        (r"\bWrite-Host\b|\bWrite-Output\b|\bWrite-Information\b|^\s*echo\b", "output at startup (the script must print nothing)"),
    ]:
        for m in re.finditer(pattern, text, flags=re.M):
            line = text.count("\n", 0, m.start()) + 1
            if not text.splitlines()[line - 1].lstrip().startswith("#"):
                problems.append(f"line {line}: {what}")
    # 5. subcommands and flags exist
    commands, flags = cli_commands_and_flags(cli_text)
    if not {"print", "z", "init"} <= commands:
        problems.append(f"could not read the subcommands from cli.rs (got {sorted(commands)})")
    used_cmds = set(re.findall(r"@\('(print)'", text)) | set(re.findall(r"RustyPromptExe\s+(z|print|init|themes|preview|status)\b", text))
    for c in used_cmds:
        if c not in commands:
            problems.append(f"the script calls `rusty-prompt {c}`, which does not exist")
    z_actions = set(re.findall(r"RustyPromptExe\s+z\s+([a-z]+)", text))
    for a in z_actions:
        if f'Some("{a}")' not in cli_text:
            problems.append(f"the script calls `rusty-prompt z {a}`, which does not exist")
    used_flags = set(re.findall(r"'(--[a-z-]+)'", text))
    for f in sorted(used_flags):
        if f not in flags:
            problems.append(f"the script passes {f}, which rusty-prompt does not accept")
    # 6. OSC sequences
    emitted = []
    for m in re.finditer(r"__Rusty_Osc\s+\(?'([^']*)'", text):
        emitted.append(m.group(1))
    if "[char]27" not in text or "[char]7" not in text:
        problems.append("OSC sequences must be built from [char]27 (ESC) and [char]7 (BEL)")
    for want in DOCUMENTED_OSC:
        if not any(e.startswith(want) for e in emitted):
            problems.append(f"documented sequence OSC {want} is never emitted")
    for e in emitted:
        if not any(e.startswith(w) for w in DOCUMENTED_OSC):
            problems.append(f"emitted sequence OSC {e} is not documented")
    head = header(text)
    for want in ["133;A", "133;B", "133;C", "133;D;<exit code>", '9;9;"<path>"', "7;file://<host>/<path>"]:
        if want not in head:
            problems.append(f"the script header does not document OSC {want}")
        if doc_text is not None and want.split("<")[0] not in doc_text:
            problems.append(f"docs/PROMPT.md does not document OSC {want}")
    # 7. environment variables
    code = "\n".join(l for l in text.splitlines() if not l.lstrip().startswith("#"))
    used = set(re.findall(r"\$env:(RUSTY_[A-Z0-9_]+)", code))
    documented = set(re.findall(r"RUSTY_[A-Z0-9_]+", head))
    for v in sorted(used - documented):
        problems.append(f"{v} is read by the code but not documented in the header")
    for v in sorted(documented - used):
        problems.append(f"{v} is documented in the header but never read")
    # 8. settings shortcuts
    problems += check_config_integration(text)
    return problems


def self_test():
    ok = "function f { param($a) $x = @{ k = 'it''s' }; \"v: $($a.Count) `\" done\"; # ) comment\n return (1 + (2)) }\n"
    assert tokenize(ok) == [], tokenize(ok)
    assert tokenize("function f {") != []
    assert tokenize("$x = (1 + 2") != []
    assert tokenize("$x = 'open") != []
    assert tokenize('$x = "open') != []
    assert tokenize("$x = 1 )") != []
    assert tokenize("$x = \"a $( (1) ) b\"\n") == []
    assert tokenize("<# ) #>\n@'\n)\n'@\n") == []
    assert tokenize("$s = '#'; $t = '(' ") == []
    sample = "Set-StrictMode -Version 2.0\n"
    assert any("non-ASCII" in p for p in check_script(sample + "# é\n", (sample + "# é\n").encode(), "", None))
    bom = b"\xef\xbb\xbf" + (sample + "# é\n").encode()
    assert not any("non-ASCII" in p for p in check_script(sample + "# é\n", bom, "", None))
    assert any("strict" in p for p in check_script("x\n", b"x\n", "", None))
    assert any("COM" in p for p in check_script(sample + "New-Object -ComObject X\n", b"", "", None))
    assert any("output" in p for p in check_script(sample + "Write-Host hi\n", b"", "", None))
    assert any("rconfig is missing" in p for p in check_config_integration("x\n"))
    good = (
        "function global:rconfig { & 'rusty-config.exe' @args }\n"
        "Set-PSReadLineKeyHandler -Chord Enter -ScriptBlock {\n"
        "  if ($line.Trim() -eq '/config') { RevertLine(); Insert('rconfig') }\n"
        "  [x]::AcceptLine()\n}\n"
    )
    assert check_config_integration(good) == [], check_config_integration(good)
    assert any("Enter handler" in p for p in check_config_integration(good.replace("Insert('rconfig')", "")))
    print("prompt-check: self-test ok")


def main():
    if "--self-test" in sys.argv:
        self_test()
        return 0
    raw = open(SCRIPT, "rb").read()
    text = raw.decode("utf-8-sig", errors="replace")
    cli_text = open(CLI, encoding="utf-8").read()
    doc_text = open(DOC, encoding="utf-8").read() if os.path.exists(DOC) else None
    problems = check_script(text, raw, cli_text, doc_text)
    for p in problems:
        print(f"prompt-check: {p}")
    if problems:
        return 1
    print("prompt-check: ok (ASCII, strict mode, balanced, silent, subcommands and OSC sequences match)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
