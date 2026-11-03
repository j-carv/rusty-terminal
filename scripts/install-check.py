#!/usr/bin/env python3
"""Linux-side checks for the Windows installer files (PowerShell cannot run here).

    python3 -I scripts/install-check.py            # run all checks (exit 1 on failure)
    python3 -I scripts/install-check.py --write    # regenerate scripts/rusty-context-menu*.reg

1. .lnk writer: the byte layout of `New-LnkBytes` in install.ps1 is rebuilt here
   (`build_lnk`) and parsed back with an independent MS-SHLLINK reader (`parse_lnk`) that
   checks every field and offset. To catch drift between this port and the PowerShell code,
   the CLSID bytes and the order/types of every `$w.Write([type]...)` call in `New-LnkBytes`
   are extracted from install.ps1 and compared with the port's own sequence.
2. Constants: menu text, registry keys, and the command templates are read from install.ps1,
   so the .reg files cannot silently diverge from the script.
3. .reg files: generated from those constants (REG_EXPAND_SZ so %LOCALAPPDATA% expands) and
   compared with the committed files; the hex(2) values are decoded back and compared too.
4. Prompt: the profile block text, the add / update / remove round trip (a Python port of
   Set-PromptBlock and of the uninstall regex), the files copied and removed, the -Icon option.
5. Mods engine: install.ps1 copies rusty-luau.dll next to rterm.exe, uninstall.ps1 removes it,
   -Mods is wired, and the zip layout of package-release.sh (and .ps1) has the DLL at its root,
   where install.ps1's search (Find-Binary, simulated here on the zip and on a dev tree) finds it.
6. Settings modal (rusty_ui.dll): packaged by both scripts, copied by Install-UiHost, removed by uninstall.ps1.
"""
import re
import struct
import sys
import uuid
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
INSTALL = SCRIPTS / "install.ps1"
UNINSTALL = SCRIPTS / "uninstall.ps1"
MSI_SMOKE = SCRIPTS / "msi-smoke.ps1"
WXS = SCRIPTS.parent / "installer" / "rusty.wxs"
REG_ADD = SCRIPTS / "rusty-context-menu.reg"
REG_REMOVE = SCRIPTS / "rusty-context-menu-remove.reg"
EXE_REG = r"%LOCALAPPDATA%\Programs\Rusty\rterm.exe"


# ---------------------------------------------------------------------------------------------
# Constants read from install.ps1

def ps_source(path=INSTALL):
    return path.read_text(encoding="ascii")  # the scripts must stay ASCII (PowerShell 5.1)


def ps_string(src, name):
    m = re.search(r"^\$%s = ('(?:[^']|'')*'|\"[^\"]*\")\s*$" % name, src, re.M)
    assert m, f"constant ${name} not found"
    lit = m.group(1)
    return lit[1:-1].replace("''", "'") if lit[0] == "'" else lit[1:-1]


def ps_int(src, name):
    m = re.search(r"^\$%s = (0x[0-9A-Fa-f]+|\d+)\s*$" % name, src, re.M)
    assert m, f"constant ${name} not found"
    return int(m.group(1), 0)


def ps_list(src, name):
    m = re.search(r"^\$%s = @\((.*?)\n\)" % name, src, re.M | re.S)
    assert m, f"list ${name} not found"
    return re.findall(r"'([^']*)'", m.group(1))


# ---------------------------------------------------------------------------------------------
# .lnk: Python port of New-LnkBytes (same write order and types)

class Writer:
    def __init__(self):
        self.out = bytearray()
        self.trace = []

    def put(self, kind, value):
        fmt = {"uint32": "<I", "int32": "<i", "uint64": "<Q", "uint16": "<H", "byte": "<B"}
        if kind == "byte[]":
            self.out += bytes(value)
        else:
            self.out += struct.pack(fmt[kind], value)
        self.trace.append(kind)


# Order of Write calls in the source of New-LnkBytes (the StringData loop appears once).
PS_SEQUENCE = (
    ["uint32", "byte[]", "uint32", "uint32", "uint64", "uint64", "uint64", "uint32", "int32",
     "uint32", "uint16", "uint16", "uint32", "uint32"]            # header
    + ["uint32"] * 3 + ["uint32"] * 6 + ["uint32"] * 4            # LinkInfo header, VolumeID
    + ["byte", "byte[]", "byte", "byte", "byte[]", "uint16", "uint16"]
    + ["uint16", "byte[]"]                                         # one StringData item
    + ["uint32"]                                                   # TerminalBlock
)


def build_lnk(src, target, workdir, icon, icon_index):
    flags = ps_int(src, "LnkFlags")
    show = ps_int(src, "LnkShowNormal")
    description = ps_string(src, "LnkDescription")
    w = Writer()
    ansi = target.encode("ascii", "replace")
    uni = target.encode("utf-16-le")
    w.put("uint32", 0x4C)
    w.put("byte[]", uuid.UUID("00021401-0000-0000-C000-000000000046").bytes_le)
    w.put("uint32", flags)
    w.put("uint32", 0x20)
    for _ in range(3):
        w.put("uint64", 0)
    w.put("uint32", 0)
    w.put("int32", icon_index)
    w.put("uint32", show)
    w.put("uint16", 0)
    w.put("uint16", 0)
    w.put("uint32", 0)
    w.put("uint32", 0)
    header_size, volume_size = 0x24, 0x11
    volume_off = header_size
    base_off = volume_off + volume_size
    suffix_off = base_off + len(ansi) + 1
    base_uni_off = suffix_off + 1
    suffix_uni_off = base_uni_off + len(uni) + 2
    info_size = suffix_uni_off + 2
    for v in (info_size, header_size, 1, volume_off, base_off, 0, suffix_off, base_uni_off,
              suffix_uni_off):
        w.put("uint32", v)
    for v in (volume_size, 3, 0, 0x10):
        w.put("uint32", v)
    w.put("byte", 0)
    w.put("byte[]", ansi)
    w.put("byte", 0)
    w.put("byte", 0)
    w.put("byte[]", uni)
    w.put("uint16", 0)
    w.put("uint16", 0)
    for s in (description, workdir, icon):
        w.put("uint16", len(s))
        w.put("byte[]", s.encode("utf-16-le"))
    w.put("uint32", 0)
    return bytes(w.out), w.trace


def parse_lnk(b):
    """Independent MS-SHLLINK reader; asserts the structure and returns the decoded fields."""
    u16 = lambda o: struct.unpack_from("<H", b, o)[0]
    u32 = lambda o: struct.unpack_from("<I", b, o)[0]
    assert u32(0) == 0x4C, "HeaderSize"
    assert b[4:20] == uuid.UUID("00021401-0000-0000-C000-000000000046").bytes_le, "LinkCLSID"
    flags = u32(20)
    f = {}
    f["attrs"], f["size"] = u32(24), u32(52)
    f["icon_index"] = struct.unpack_from("<i", b, 56)[0]
    f["show"] = u32(60)
    assert u16(64) == 0 and u16(66) == 0 and u32(68) == 0 and u32(72) == 0, "HotKey/reserved"
    assert flags & 0x80, "IsUnicode must be set (string data is UTF-16)"
    pos = 76
    assert not flags & 1, "no LinkTargetIDList expected"
    assert flags & 2, "HasLinkInfo"
    info = pos
    size, hsize, lflags, vol, base, cnrl, suffix = struct.unpack_from("<7I", b, info)
    assert hsize == 0x24 and lflags == 1 and cnrl == 0
    base_u, suffix_u = struct.unpack_from("<2I", b, info + 0x1C)
    for off in (vol, base, suffix, base_u, suffix_u):
        assert hsize <= off < size, "LinkInfo offset out of range"
    vsize, dtype, serial, label_off = struct.unpack_from("<4I", b, info + vol)
    assert vsize > 0x10 and dtype == 3 and label_off == 0x10 and vsize == base - vol

    def cstr(o):
        end = b.index(b"\0", o)
        return b[o:end].decode("ascii")

    def wstr(o):
        end = o
        while b[end:end + 2] != b"\0\0":
            end += 2
        return b[o:end].decode("utf-16-le")

    f["base_ansi"], f["suffix_ansi"] = cstr(info + base), cstr(info + suffix)
    f["base"], f["suffix"] = wstr(info + base_u), wstr(info + suffix_u)
    assert info + size == info + suffix_u + 2, "LinkInfoSize covers every string"
    pos = info + size
    names = {}
    for bit, key in ((0x04, "name"), (0x08, "relative"), (0x10, "workdir"), (0x20, "args"),
                     (0x40, "icon")):
        if flags & bit:
            n = u16(pos)
            names[key] = b[pos + 2:pos + 2 + 2 * n].decode("utf-16-le")
            pos += 2 + 2 * n
    assert u32(pos) < 4, "TerminalBlock"
    assert pos + 4 == len(b), "no trailing bytes"
    f.update(names)
    f["target"] = f["base"] + f["suffix"]
    return f


def check_lnk(src):
    ps = ps_source()
    body = re.search(r"function New-LnkBytes.*?\n}\n", ps, re.S)
    assert body, "New-LnkBytes not found"
    code = body.group(0)
    clsid = re.search(r"\[byte\[\]\]\(((?:0x[0-9A-Fa-f]{2},?\s*)+)\)", code)
    assert clsid, "CLSID bytes not found"
    got = bytes(int(x, 16) for x in re.findall(r"0x([0-9A-Fa-f]{2})", clsid.group(1)))
    assert got == uuid.UUID("00021401-0000-0000-C000-000000000046").bytes_le, "CLSID bytes"
    kinds = re.findall(r"\$w\.Write\(\[(\w+)(\[\])?\]", code)
    source_seq = [k + ("[]" if arr else "") for k, arr in kinds]
    assert source_seq == PS_SEQUENCE, "Write sequence in install.ps1 differs from this port:\n%s\n%s" % (
        source_seq, PS_SEQUENCE)
    cases = [
        (r"C:\Users\ana\AppData\Local\Programs\Rusty\rterm.exe", "ana"),
        (r"D:\Meus Programas\Rusty\rterm.exe", "spaces"),
        ("C:\\Users\\Jo\u00e3o\\AppData\\Local\\Programs\\Rusty\\rterm.exe", "non-ascii"),
    ]
    for target, label in cases:
        workdir = target.rsplit("\\", 1)[0]
        for index in (ps_int(src, "IconIndexRusted"), ps_int(src, "IconIndexForged")):
            data, trace = build_lnk(src, target, workdir, target, index)
            expected = list(PS_SEQUENCE)
            i = expected.index("uint16", len(expected) - 3)  # StringData item 1 of 3
            expected[i:i + 2] = ["uint16", "byte[]"] * 3
            assert trace == expected, "write trace"
            f = parse_lnk(data)
            assert f["target"] == target and f["suffix"] == "", label
            assert f["base_ansi"] == target.encode("ascii", "replace").decode("ascii")
            assert f["name"] == ps_string(src, "LnkDescription")
            assert f["workdir"] == workdir and f["icon"] == target
            assert f["icon_index"] == index and f["show"] == 1 and f["attrs"] == 0x20
            # Layout invariants the shell depends on.
            assert len(data) == 76 + struct.unpack_from("<I", data, 76)[0] + sum(
                2 + 2 * len(s) for s in (f["name"], f["workdir"], f["icon"])) + 4
    print(f"ok  lnk: {len(cases)} layouts x 2 icons built and parsed back, Write sequence matches install.ps1")


# ---------------------------------------------------------------------------------------------
# .reg files

def hex2(text):
    raw = (text + "\0").encode("utf-16-le")
    items = [f"{x:02x}" for x in raw]
    lines, cur = [], "hex(2):"
    for i, item in enumerate(items):
        piece = item + ("," if i + 1 < len(items) else "")
        if len(cur) + len(piece) > 76:
            lines.append(cur + "\\")
            cur = "  "
        cur += piece
    lines.append(cur)
    return "\r\n".join(lines)


def unhex2(block):
    body = block.replace("\\\r\n", "").replace("\\\n", "")
    body = body[len("hex(2):"):].replace(" ", "")
    raw = bytes(int(x, 16) for x in body.split(","))
    assert raw[-2:] == b"\0\0"
    return raw[:-2].decode("utf-16-le")


def reg_files(src):
    text = ps_string(src, "MenuText")
    keys = ps_list(src, "MenuSubKeys")
    ps_args = ps_string(src, "PsArguments")
    command = '"%s" --cmd "powershell.exe %s"' % (EXE_REG, ps_args)
    icon = '"%s",%d' % (EXE_REG, ps_int(src, "IconIndexRusted"))
    add = ["Windows Registry Editor Version 5.00", "",
           "; Rusty: Explorer menu 'Open in Rusty' (current user only).",
           "; Paths are REG_EXPAND_SZ (hex(2)) so Explorer expands %LOCALAPPDATA%.",
           "; Generated by scripts/install-check.py --write; do not edit by hand.",
           "; Opens Windows PowerShell 5.1; for another shell use scripts/install.ps1 -Shell.", ""]
    remove = ["Windows Registry Editor Version 5.00", "",
              "; Removes the 'Open in Rusty' menu that rusty-context-menu.reg created.", ""]
    expected = {}
    for parent in keys:
        key = "HKEY_CURRENT_USER\\%s\\Rusty" % parent
        add += [f"[{key}]", f'@="{text}"', f'"Icon"={hex2(icon)}', "",
                f"[{key}\\command]", f"@={hex2(command)}", ""]
        remove += [f"[-{key}]", ""]
        expected[key] = (text, icon, command)
    return "\r\n".join(add) + "\r\n", "\r\n".join(remove) + "\r\n", expected


def check_reg(src, write):
    add, remove, expected = reg_files(src)
    if write:
        REG_ADD.write_bytes(add.encode("ascii"))
        REG_REMOVE.write_bytes(remove.encode("ascii"))
        print("wrote", REG_ADD.name, "and", REG_REMOVE.name)
    for path, want in ((REG_ADD, add), (REG_REMOVE, remove)):
        have = path.read_bytes().decode("ascii")
        assert have == want, f"{path.name} differs from the generated text (run --write)"
    # Decode the committed file back, independently of the generator above.
    have = REG_ADD.read_bytes().decode("ascii")
    sections = re.findall(r"^\[(HKEY_[^\]]+)\]\r\n((?:.*\r\n)*?)\r\n", have, re.M)
    seen = {}
    for name, body in sections:
        seen[name] = body
    for key, (text, icon, command) in expected.items():
        main = seen[key]
        assert f'@="{text}"' in main
        m = re.search(r'"Icon"=(hex\(2\):[0-9a-f,\\\r\n ]+)', main)
        assert m and unhex2(m.group(1)) == icon, "Icon value"
        m = re.search(r"@=(hex\(2\):[0-9a-f,\\\r\n ]+)", seen[key + "\\command"])
        assert m and unhex2(m.group(1)) == command, "command value"
    assert have.count("[-") == 0
    rm = REG_REMOVE.read_bytes().decode("ascii")
    for key in expected:
        assert f"[-{key}]" in rm
    # uninstall.ps1 must use the same keys as install.ps1.
    assert ps_list(ps_source(UNINSTALL), "MenuSubKeys") == ps_list(src, "MenuSubKeys")
    assert ps_string(ps_source(UNINSTALL), "MenuKeyName") == ps_string(src, "MenuKeyName") == "Rusty"
    print(f"ok  reg: {len(expected)} keys, hex(2) values decode to the expected strings")


def check_ascii():
    for p in (INSTALL, UNINSTALL):
        p.read_bytes().decode("ascii")  # raises on non-ASCII (PowerShell 5.1 reads BOM-less files as ANSI)
        text = p.read_text()
        for needle in ("Set-StrictMode -Version Latest", "$ErrorActionPreference = 'Stop'"):
            assert needle in text, f"{p.name} lacks {needle}"
        code = re.sub(r"<#.*?#>", "", text, flags=re.S)  # help block and comments may name COM
        code = re.sub(r"(?m)^\s*#.*$", "", code)
        assert "-ComObject" not in code and "WScript.Shell" not in code, "COM is forbidden"
    print("ok  ps1: ASCII only, strict mode on, no COM")


APPLETS = SCRIPTS.parent / "utils" / "src" / "applets.rs"
ALIAS_SCRIPT = SCRIPTS.parent / "utils" / "shell" / "rusty-unix.ps1"


def applet_names():
    """Command names from the table in utils/src/applets.rs (entries `a("ls", ...)` / `g("env", ...)`)."""
    text = APPLETS.read_text(encoding="utf-8")
    return [a or b for a, b in re.findall(r'^\s+(?:[ag]\("([a-z0-9_-]+)",|name: "([a-z0-9_-]+)",)', text, re.M)]


def check_utils(src):
    """The Unix-commands part of the installer and the PowerShell alias script."""
    names = applet_names()
    assert len(names) >= 20 and names == sorted(names), "applet table must be sorted"
    assert ps_string(src, "UtilsExeName") == "rusty-utils.exe"
    assert ps_string(src, "BinDirName") == "bin"
    assert ps_string(src, "AliasScriptName") == "rusty-unix.ps1"
    un = ps_source(UNINSTALL)
    for needle in ("rusty-utils.exe", "rusty-unix.ps1", "'bin'", "--list"):
        assert needle in un, f"uninstall.ps1 does not mention {needle}"
    for needle in ("--list", "HardLink", "Copy-Item"):
        assert needle in src, f"install.ps1 does not mention {needle}"
    script = ALIAS_SCRIPT.read_bytes().decode("ascii")  # PowerShell 5.1 reads BOM-less files as ANSI
    code = re.sub(r"(?m)^\s*#.*$", "", script)
    assert "-ComObject" not in code and "WScript.Shell" not in code, "COM is forbidden"
    aliases = re.search(r"\$RustyAliases = @\(([^)]*)\)", script)
    funcs = re.search(r"\$RustyFunctions = @\(([^)]*)\)", script)
    assert aliases and funcs, "alias lists not found in rusty-unix.ps1"
    listed = re.findall(r"'([^']+)'", aliases.group(1)) + re.findall(r"'([^']+)'", funcs.group(1))
    for n in listed:
        assert n in names, f"rusty-unix.ps1 overrides '{n}', which is not a Rusty command"
    # Every PowerShell default alias that clashes with a Rusty command must be removed.
    ps_default_aliases = {"ls", "cat", "cp", "mv", "rm", "echo", "sort", "tee", "pwd", "sleep", "diff", "clear", "man", "kill", "ps"}
    for n in sorted(ps_default_aliases & set(names)):
        assert n in listed or n == "mkdir", f"PowerShell alias '{n}' hides the Rusty command and is not removed"
    for keep in ("cd", "cls"):
        assert f"'{keep}'" not in script.split("$RustyAliases")[1].split(")")[0], f"'{keep}' must stay"
    print(f"ok  utils: {len(names)} commands, installer constants and alias script ({len(listed)} overrides) consistent")


ROOT = SCRIPTS.parent
# The block the terminal integration expects in the profiles (default install folder).
EXPECTED_BLOCK = "\r\n".join([
    "# >>> rusty-prompt >>>",
    'if (Test-Path "$env:LOCALAPPDATA\\Programs\\Rusty\\bin\\rusty-prompt.exe") {',
    '    $global:RustyPromptExe = "$env:LOCALAPPDATA\\Programs\\Rusty\\bin\\rusty-prompt.exe"',
    '    . "$env:LOCALAPPDATA\\Programs\\Rusty\\shell\\rusty-init.ps1"',
    "}",
    "# <<< rusty-prompt <<<",
])
EXPECTED_REMOVE_REGEX = r"(?s)\r?\n?# >>> rusty-prompt >>>.*?# <<< rusty-prompt <<<\r?\n?"


def ps_code(text):
    """PowerShell source without the help block and comment lines."""
    code = re.sub(r"<#.*?#>", "", text, flags=re.S)
    return re.sub(r"(?m)^\s*#.*$", "", code)


def render_block(src, default_dir):
    lines = [ps_string(src, "PromptBlockBegin")] + [
        l.replace("<DIR>", default_dir) for l in ps_list(src, "PromptBlockBody")
    ] + [ps_string(src, "PromptBlockEnd")]
    return "\r\n".join(lines)


def add_block(text, block, inner):
    """Python port of Set-PromptBlock (text is the profile decoded as Latin-1)."""
    m = re.search(inner, text)
    if m:
        return text[:m.start()] + block + text[m.end():]
    if not text:
        return block + "\r\n"
    return text + "\r\n" + block + "\r\n"


def check_prompt(src):
    un = ps_source(UNINSTALL)
    # Names shared by the two scripts and by the repository.
    for name, want in (("PromptExeName", "rusty-prompt.exe"), ("InitScriptName", "rusty-init.ps1"),
                       ("ShellDirName", "shell")):
        assert ps_string(src, name) == ps_string(un, name) == want, name
    cargo = (ROOT / "prompt" / "Cargo.toml").read_text()
    assert re.search(r'\[\[bin\]\]\s*name = "rusty-prompt"', cargo), "prompt/Cargo.toml binary name"
    init = (ROOT / "shell" / "rusty-init.ps1").read_text(encoding="ascii")
    assert "RustyPromptExe" in init, "rusty-init.ps1 does not read $RustyPromptExe"
    assert (ROOT / "src" / "bin" / "rusty-config.rs").is_file(), "src/bin/rusty-config.rs"
    code, uncode = ps_code(src), ps_code(un)
    for needle in ("rusty-config.exe", "Install-Prompt", "Set-PromptBlock", "CurrentUserCurrentHost",
                   "$PromptProfile", "'pwsh', 'powershell'"):
        assert needle in code, f"install.ps1 does not use {needle}"
    for needle in ("rusty-config.exe", "Remove-Prompt", "Remove-PromptBlock", "CurrentUserCurrentHost",
                   "$PromptBlockPattern", "'pwsh', 'powershell'"):
        assert needle in uncode, f"uninstall.ps1 does not use {needle}"
    for keep in ("z.txt", "prompt.ini", "themes", "config.ini"):
        assert keep not in uncode, f"uninstall.ps1 must not touch the user data ({keep})"
    assert re.search(r"\[switch\]\$PromptProfile\b", src) and re.search(r"\[switch\]\$NoPrompt\b", src)
    # The block, exactly as the integration documents it.
    default = ps_string(src, "DefaultInstallText")
    assert default == r"$env:LOCALAPPDATA\Programs\Rusty"
    block = render_block(src, default)
    assert block == EXPECTED_BLOCK, "profile block differs:\n" + block
    # The uninstall regex is the documented one and removes what the install adds, byte for byte.
    remove = ps_string(un, "PromptBlockPattern")
    assert remove == EXPECTED_REMOVE_REGEX, "uninstall regex"
    inner = ps_string(src, "PromptBlockPattern")
    assert re.search(inner, block) and re.fullmatch(inner, block)
    other = render_block(src, r"D:\Apps\Rusty")
    samples = ["", "A", "A\r\n", "A\n", "A\r\nB\r\n", "\r\n", "# my profile\r\nSet-Alias x y\r\n\r\n"]
    for text in samples:
        added = add_block(text, block, inner)
        assert added.count("# >>> rusty-prompt >>>") == 1
        assert add_block(added, block, inner) == added, "install is not idempotent"
        assert re.sub(remove, "", added) == text, f"remove(add({text!r})) differs"
        moved = add_block(added, other, inner)
        assert moved.count("# >>> rusty-prompt >>>") == 1 and "D:\\Apps\\Rusty" in moved and "LOCALAPPDATA" not in moved
        assert re.sub(remove, "", moved) == text, "update then remove"
    middle = "A\r\n" + "\r\n" + block + "\r\n" + "B\r\n"
    assert re.sub(remove, "", middle) == "A\r\nB\r\n", "block in the middle"
    print(f"ok  prompt: profile block matches the documented one, {len(samples)} profiles round-trip (add, update, remove)")


def check_icon(src):
    m = re.search(r"\[ValidateSet\('rusted', 'forged'\)\]\s*\[string\]\$Icon = 'rusted'", src)
    assert m, "-Icon must be ValidateSet('rusted', 'forged') with 'rusted' as default"
    assert ps_int(src, "IconIndexRusted") == 0 and ps_int(src, "IconIndexForged") == 1
    assert "'\"{0}\",{1}' -f $Exe, $IconIndex" in src, "context menu Icon value must use the chosen index"
    assert src.count("$iconIndex") >= 3, "the Start Menu and Desktop shortcuts must use the chosen index"
    root_build = (ROOT / "build.rs").read_text()
    assert root_build.index("rterm-rusted.ico") < root_build.index("rterm-forged.ico"), "icon group order"
    for name in ("rterm-rusted.ico", "rterm-forged.ico"):
        data = (ROOT / "res" / name).read_bytes()
        assert data[:4] == b"\0\0\1\0" and struct.unpack_from("<H", data, 4)[0] >= 1, name
    print("ok  icon: -Icon rusted|forged maps to rterm.exe,0 / rterm.exe,1 (context menu and shortcuts)")


ENGINE_DLL = "rusty-luau.dll"
PACKAGE_SH = SCRIPTS.parent / "scripts" / "package-release.sh"
PACKAGE_PS1 = SCRIPTS / "package-release.ps1"
HOST_RS = SCRIPTS.parent / "src" / "platform" / "mods" / "dll" / "host.rs"


def package_pairs_sh():
    """(source, package path) of FILES in package-release.sh; sources without the $ROOT/ prefix."""
    text = PACKAGE_SH.read_text(encoding="utf-8")
    m = re.search(r"^FILES=\((.*?)^\)", text, re.M | re.S)
    assert m, "FILES list not found in package-release.sh"
    return re.findall(r'"\$(?:ROOT|REL)/([^"]+?):([^"]+)"', m.group(1))


def find_binary_candidates(src, name):
    """Paths Find-Binary tries for `name`, in order, relative to the package (or repo) root.
    $PSScriptRoot is 'scripts' in both layouts; $root is the root itself."""
    body = re.search(r"function Find-Binary.*?\n}\n", src, re.S)
    assert body, "Find-Binary not found in install.ps1"
    out = []
    for m in re.finditer(r'\(Join-Path \$(PSScriptRoot|root) (?:"([^"]*)"|\$Name)\)', body.group(0)):
        rel = (m.group(2) if m.group(2) is not None else "$Name").replace("$Name", name).replace("\\", "/")
        base = "scripts" if m.group(1) == "PSScriptRoot" else ""
        out.append("/".join(part for part in (base, rel) if part))
    return out


def check_engine(src):
    un = ps_source(UNINSTALL)
    assert ps_string(src, "LuauExeName") == ps_string(un, "LuauExeName") == ENGINE_DLL, "LuauExeName"
    host = HOST_RS.read_text(encoding="utf-8")
    assert re.search(r'ENGINE_FILE: &str = "%s";' % re.escape(ENGINE_DLL), host), \
        "src/platform/mods/host.rs looks for another engine file name"
    # install.ps1: the engine goes to the folder of rterm.exe, which is where rterm.exe looks first.
    body = re.search(r"function Install-Engine.*?\n}\n", src, re.S)
    assert body, "Install-Engine not found"
    assert "Find-Binary $LuauExeName" in body.group(0) and "Join-Path $Dir $LuauExeName" in body.group(0), \
        "Install-Engine does not copy the engine from Find-Binary"
    assert "$dest = Join-Path $InstallDir 'rterm.exe'" in src, "rterm.exe is not in the install folder"
    assert re.search(r"^Install-Engine \$InstallDir$", src, re.M), "Install-Engine is not called in the main section"
    # The search, simulated on three layouts: the zip, a dev tree (target\mods) and no engine at all.
    cands = find_binary_candidates(src, ENGINE_DLL)
    pairs = package_pairs_sh()
    dll = [(s, d) for s, d in pairs if d.endswith(ENGINE_DLL)]
    assert dll == [("target/mods/" + ENGINE_DLL, ENGINE_DLL)], \
        "package-release.sh must package target/mods/rusty-luau.dll at the root of the zip: %r" % dll
    package = {d for _, d in pairs}
    dev_tree = {"target/mods/" + ENGINE_DLL}

    def found(files):
        return next((c for c in cands if c in files), None)

    assert found(package) == ENGINE_DLL, "the zip does not have the engine where install.ps1 looks: %r" % found(package)
    assert found(dev_tree) == "target/mods/" + ENGINE_DLL, "dev tree: install.ps1 does not find target\\mods"
    assert found(set()) is None, "no engine: Find-Binary must come back empty"
    req = re.search(r"required = \[(.*?)\]", PACKAGE_SH.read_text(encoding="utf-8"), re.S)
    assert req and '"%s"' % ENGINE_DLL in req.group(1), "package-release.sh does not check the zip for the engine"
    ps1 = PACKAGE_PS1.read_text(encoding="utf-8")
    assert re.search(r"@\(\"\$root\\target\\mods\\rusty-luau\.dll\", 'rusty-luau\.dll'\)", ps1), \
        "package-release.ps1 does not package the engine at the root of the zip"
    req = re.search(r"\$required = @\((.*?)\)\n", ps1, re.S)
    assert req and "'%s'" % ENGINE_DLL in req.group(1), "package-release.ps1 does not check the zip for the engine"
    # uninstall.ps1 removes it, and does not touch %APPDATA% (the mods are the user's).
    m = re.search(r"foreach \(\$name in @\('rterm\.exe'([^)]*)\)\)", ps_code(un))
    assert m and "$LuauExeName" in m.group(1), "uninstall.ps1 does not remove the engine"
    assert "env:APPDATA" not in ps_code(un), "uninstall.ps1 must not touch %APPDATA%"
    # The mods host (rusty_mods.dll, the mods-dll crate): packaged at the zip root, copied and removed like the engine.
    host_dll = "rusty_mods.dll"
    assert any(d == host_dll for _, d in pairs), "package-release.sh must package rusty_mods.dll at the root of the zip"
    assert "rusty_mods.dll" in PACKAGE_PS1.read_text(encoding="utf-8"), "package-release.ps1 does not package rusty_mods.dll"
    assert any(d == "rusty_ui.dll" for _, d in pairs) and "rusty_ui.dll" in PACKAGE_PS1.read_text(encoding="utf-8"), "the settings modal DLL rusty_ui.dll must be packaged by both scripts"
    assert re.search(r"^Install-ModHost \$InstallDir$", src, re.M), "Install-ModHost is not called in the main section"
    assert host_dll in ps_string(src, "ModsDllName") and host_dll in ps_string(un, "ModsDllName"), "ModsDllName"
    print(f"ok  mods host: rusty_mods.dll packaged, copied by install.ps1 and removed by uninstall.ps1")
    # The settings modal (rusty_ui.dll, ui-dll crate): copied next to rterm.exe by Install-UiHost, removed by uninstall.ps1.
    ui_dll = "rusty_ui.dll"
    assert ps_string(src, "UiDllName") == ps_string(un, "UiDllName") == ui_dll, "UiDllName"
    body = re.search(r"function Install-UiHost.*?\n}\n", src, re.S)
    assert body and "Find-Binary $UiDllName" in body.group(0) and "Join-Path $Dir $UiDllName" in body.group(0), \
        "Install-UiHost does not copy rusty_ui.dll next to rterm.exe"
    assert re.search(r"^Install-UiHost \$InstallDir$", src, re.M), "Install-UiHost is not called in the main section"
    rm = re.search(r"foreach \(\$name in @\('rterm\.exe'([^)]*)\)\)", ps_code(un))
    assert rm and "$UiDllName" in rm.group(1), "uninstall.ps1 does not remove rusty_ui.dll"
    print("ok  settings modal: rusty_ui.dll packaged, copied by Install-UiHost and removed by uninstall.ps1")
    print(f"ok  engine: copied next to rterm.exe, removed by uninstall, found in the zip root and in target\\mods, "
          f"absent is skipped")


def check_install_dir(src):
    """HKCU\\Software\\Rusty\\InstallDir: the MSI and install.ps1 write the same value (the folder with a
    trailing backslash, as Windows Installer stores [INSTALLDIR]); uninstall.ps1 removes it; msi-smoke.ps1
    compares it without the trailing backslash and without case."""
    key = ps_string(src, "RustyRegKey")
    name = ps_string(src, "InstallDirValueName")
    assert key == r"Software\Rusty" and name == "InstallDir", "install.ps1: HKCU key and value name"
    un = ps_source(UNINSTALL)
    assert ps_string(un, "RustyRegKey") == key and ps_string(un, "InstallDirValueName") == name, \
        "uninstall.ps1 must use the key and value name of install.ps1"
    wxs = WXS.read_text(encoding="utf-8")
    assert re.search(r'<RegistryValue Root="HKCU" Key="Software\\Rusty" Name="InstallDir" Type="string" '
                     r'Value="\[INSTALLDIR\]" />', wxs), "rusty.wxs does not write HKCU\\Software\\Rusty\\InstallDir"
    body = re.search(r"^function Set-InstallDirValue.*?\n}\n", src, re.S | re.M)
    assert body and r"TrimEnd('\') + '\'" in body.group(0), \
        "Set-InstallDirValue must write the folder with one trailing backslash"
    assert re.search(r"^Set-InstallDirValue \$InstallDir$", src, re.M), "Set-InstallDirValue is not called in the main section"
    body = re.search(r"^function Remove-InstallDirValue.*?\n}\n", un, re.S | re.M)
    assert body and "DeleteValue($InstallDirValueName)" in body.group(0), "Remove-InstallDirValue does not delete the value"
    assert re.search(r"^Remove-InstallDirValue \$InstallDir$", un, re.M), "Remove-InstallDirValue is not called in the main section"
    smoke = MSI_SMOKE.read_text(encoding="ascii")
    assert r"$regInstallDir.TrimEnd('\') -ieq $dir.TrimEnd('\')" in smoke, \
        "msi-smoke.ps1 must compare InstallDir without the trailing backslash and without case"
    print("ok  install dir: HKCU\\Software\\Rusty\\InstallDir written by the MSI and install.ps1 (trailing backslash), removed by uninstall.ps1")


def check_mods(src):
    assert re.search(r"^\s*\[switch\]\$Mods\b", src, re.M), "install.ps1 has no -Mods switch"
    assert re.search(r"^if \(\$Mods\) \{\n    Install-Mods\n\}", src, re.M), "-Mods is not called in the main section"
    body = re.search(r"function Install-Mods.*?\n}\n", src, re.S)
    assert body, "Install-Mods not found"
    code = body.group(0)
    assert "env:APPDATA" in code and r"'Rusty\mods'" in code, "Install-Mods must use %APPDATA%\\Rusty\\mods"
    assert "Copy-Item -LiteralPath $template -Destination $target" in code and "Test-Path -LiteralPath $target" in code, \
        "Install-Mods must not overwrite an existing hello folder"
    assert ps_string(src, "ModsTemplateRel") == r"docs\mods-template\hello", "mods template path"
    print("ok  mods: -Mods creates %APPDATA%\\Rusty\\mods and copies docs\\mods-template\\hello only if present")


def main():
    src = ps_source()
    check_utils(src)
    check_prompt(src)
    check_icon(src)
    check_ascii()
    check_lnk(src)
    check_reg(src, "--write" in sys.argv[1:])
    check_engine(src)
    check_mods(src)
    check_install_dir(src)


if __name__ == "__main__":
    try:
        main()
    except AssertionError as e:
        print("FAIL:", e)
        sys.exit(1)
