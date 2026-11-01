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
"""
import re
import struct
import sys
import uuid
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
INSTALL = SCRIPTS / "install.ps1"
UNINSTALL = SCRIPTS / "uninstall.ps1"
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
        data, trace = build_lnk(src, target, workdir, target, 0)
        expected = list(PS_SEQUENCE)
        i = expected.index("uint16", len(expected) - 3)  # StringData item 1 of 3
        expected[i:i + 2] = ["uint16", "byte[]"] * 3
        assert trace == expected, "write trace"
        f = parse_lnk(data)
        assert f["target"] == target and f["suffix"] == "", label
        assert f["base_ansi"] == target.encode("ascii", "replace").decode("ascii")
        assert f["name"] == ps_string(src, "LnkDescription")
        assert f["workdir"] == workdir and f["icon"] == target
        assert f["icon_index"] == 0 and f["show"] == 1 and f["attrs"] == 0x20
        # Layout invariants the shell depends on.
        assert len(data) == 76 + struct.unpack_from("<I", data, 76)[0] + sum(
            2 + 2 * len(s) for s in (f["name"], f["workdir"], f["icon"])) + 4
    print(f"ok  lnk: {len(cases)} layouts built and parsed back, Write sequence matches install.ps1")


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
    icon = '"%s",0' % EXE_REG
    add = ["Windows Registry Editor Version 5.00", "",
           "; Rusty: menu 'Abrir Rusty aqui' no Explorer (so para o usuario atual).",
           "; Caminhos em REG_EXPAND_SZ (hex(2)) para %LOCALAPPDATA% ser expandido pelo Explorer.",
           "; Gerado por scripts/install-check.py --write; nao edite a mao.",
           "; Abre o Windows PowerShell 5.1; para outro shell use scripts/install.ps1 -Shell.", ""]
    remove = ["Windows Registry Editor Version 5.00", "",
              "; Remove o menu 'Abrir Rusty aqui' (o que rusty-context-menu.reg criou).", ""]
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


def main():
    src = ps_source()
    check_ascii()
    check_lnk(src)
    check_reg(src, "--write" in sys.argv[1:])


if __name__ == "__main__":
    try:
        main()
    except AssertionError as e:
        print("FAIL:", e)
        sys.exit(1)
