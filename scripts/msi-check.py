#!/usr/bin/env python3
"""Conferencia do instalador MSI (installer/rusty.wxs; ver docs/INSTALL.md, "Instalador MSI").

Roda no gate (scripts/verify.sh, com `python3 -I`). Sem argumentos. Uma linha por checagem (PASS, FAIL ou
SKIP); codigo 1 se alguma falhar.

Estatica (sempre):
  - o .wxs e XML valido; UpgradeCode igual ao de docs/INSTALL.md; InstallScope perUser; sem ALLUSERS;
    MajorUpgrade; so HKCU; GUIDs de componente unicos e bem formados; ids unicos; toda feature com componentes;
  - toda Source do .wxs esta no layout do pacote, e todo arquivo do pacote entra no MSI ou esta em EXCLUDED;
    scripts/package-release.sh e o .ps1 listam os mesmos arquivos;
  - cada arquivo cai onde scripts/install.ps1 o colocaria (INSTALL_PATH e a lista de applets);
  - o comando, o icone e o texto do menu de contexto, e o nome do atalho, batem com scripts/install.ps1;
  - a versao do MSI segue a tabela (vetores abaixo, pelo scripts/build-msi.sh --product-version);
  - nenhum script de build ou de pacote gera GUID;
  - regras do pacote por usuario que o light cobra como ICE (ICE38: KeyPath HKCU em todo componente; ICE64:
    RemoveFolder em toda pasta de %LOCALAPPDATA%; ICE69: atalho sem [#arquivo]; ICE03: textos de ate 255 caracteres);
  - build-msi.ps1 grava candle e light em target\msi-smoke, criada antes do WiX;
  - toda propriedade numa Condition esta em <Property> ou e embutida; a LaunchCondition so usa embutidas e a
    propriedade da RegistrySearch do build do Windows (WINBUILD, lida de CurrentBuildNumber).

Dinamica (so com wixl, msiinfo e msiextract do msitools; senao SKIP):
  - monta um pacote de mentira (cada arquivo com o proprio nome no conteudo) em target/msi-check com
    scripts/build-msi.sh, duas vezes: GUIDs de componente, features e UpgradeCode iguais;
  - msiextract: a arvore instalada e a esperada, e cada arquivo tem o conteudo da sua origem;
  - msiinfo: ProductVersion, condicao de Windows, atalho, chaves do registro e nivel da feature do Desktop.
"""
import os
import re
import shutil
import subprocess
import sys
import xml.etree.ElementTree as ET

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WXS = os.path.join(ROOT, "installer", "rusty.wxs")
BUILD_SH = os.path.join(ROOT, "scripts", "build-msi.sh")
BUILD_PS = os.path.join(ROOT, "scripts", "build-msi.ps1")
VERSION_PS = os.path.join(ROOT, "scripts", "msi-version.ps1")
PKG_SH = os.path.join(ROOT, "scripts", "package-release.sh")
PKG_PS = os.path.join(ROOT, "scripts", "package-release.ps1")
INSTALL_PS = os.path.join(ROOT, "scripts", "install.ps1")
APPLETS = os.path.join(ROOT, "utils", "src", "applets.rs")
INSTALL_DOC = os.path.join(ROOT, "docs", "INSTALL.md")
WORK = os.path.join(ROOT, "target", "msi-check")

# Arquivos do pacote que o MSI de proposito nao instala, com o motivo.
EXCLUDED = {
    "scripts/install.ps1": "o MSI substitui o instalador .ps1 (docs/INSTALL.md, 'Convivencia com o install.ps1')",
    "scripts/uninstall.ps1": "o desinstalador do MSI e 'Aplicativos' ou msiexec /x",
    "LICENSE": "a licenca (MIT) vai no zip e no repositorio; o MSI nao a instala",
}
# Destino de cada arquivo do pacote, relativo a pasta de instalacao. Espelha scripts/install.ps1: rusty-prompt.exe
# vai para bin\, rusty-unix.ps1 para a raiz. Os demais ficam no mesmo caminho do zip (docs\, shell\, mods-template).
INSTALL_PATH = {
    "rterm.exe": "rterm.exe",
    "rusty-config.exe": "rusty-config.exe",
    "rusty-prompt.exe": "bin/rusty-prompt.exe",
    "rusty-utils.exe": "bin/rusty-utils.exe",
    "rusty-luau.dll": "rusty-luau.dll",
    "rusty_mods.dll": "rusty_mods.dll",
    "rusty_ui.dll": "rusty_ui.dll",
    "shell/rusty-init.ps1": "shell/rusty-init.ps1",
    "utils/shell/rusty-unix.ps1": "rusty-unix.ps1",
}
# DLLs que o rterm.exe carrega ao lado de si (rusty-luau: motor dos mods; rusty_mods: host; rusty_ui: modal de
# configuracao). Todas tem de ir no MSI, na feature Main (ver docs/INSTALL.md, "Escolher o que instalar").
REQUIRED_DLLS = ["rusty-luau.dll", "rusty_mods.dll", "rusty_ui.dll"]
REQUIRED_DOCS = [
    "docs/INSTALL.md", "docs/MODDING.md", "docs/MODDING.en.md", "docs/MODS.md", "docs/WINDOWS-CHECKLIST.md",
    "docs/mods-template/hello/init.luau", "docs/mods-template/hello/mod.ini",
]
# Vetores da versao do MSI: (versao semver, ProductVersion), em ordem crescente.
VERSION_VECTORS = [
    ("0.1.0-alpha.1", "0.1.0.1"),
    ("0.1.0-alpha.2", "0.1.0.2"),
    ("0.1.0-alpha.99", "0.1.0.99"),
    ("0.1.0-beta.1", "0.1.0.101"),
    ("0.1.0-rc.1", "0.1.0.201"),
    ("0.1.0", "0.1.0.300"),
]
VERSION_BAD = ["0.1.0-alpha.0", "0.1.0-alpha.100", "1.2", "v0.1.0-alpha.1", "0.1.0-dev.1"]
UUID_RE = re.compile(r"^\{?[0-9A-F]{8}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{12}\}?$")
NS = "{http://schemas.microsoft.com/wix/2006/wi}"
# Propriedades que o Windows Installer ja traz (podem aparecer numa Condition sem <Property>) e palavras-chave
# da sintaxe de Condition. Tudo o mais numa Condition tem de ser um <Property> do .wxs (ver condition_checks).
BUILTIN_PROPS = {"Installed", "WindowsBuild", "VersionNT", "VersionNT64", "Privileged", "MsiNTProductType",
                 "ServicePackLevel", "Preselected"}
CONDITION_KEYWORDS = {"OR", "AND", "NOT", "XOR", "IMP", "EQV"}

results = []


def check(name, ok, detail=""):
    results.append((name, bool(ok)))
    print(f"{'PASS' if ok else 'FAIL'}  {name}" + (f"  ({detail})" if detail and not ok else ""))
    return bool(ok)


def skip(name, why):
    results.append((name, None))
    print(f"SKIP  {name}  ({why})")


def read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


def product_version_run(ver):
    """Roda o conversor da versao do MSI (a.b.c.d) e devolve o CompletedProcess. Linux: build-msi.sh. Windows:
    build-msi.ps1 -ProductVersionOnly (que usa scripts/msi-version.ps1): bash, no Windows, e o launcher do WSL, que
    sem distribuicao falha com texto em UTF-16 em vez de rodar o script."""
    if os.name == "nt":
        cmd = ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", BUILD_PS,
               "-Version", ver, "-ProductVersionOnly"]
    else:
        cmd = ["bash", BUILD_SH, "--product-version", ver]
    return subprocess.run(cmd, capture_output=True, text=True)


def applet_names():
    src = read(APPLETS)
    return re.findall(r'\b[ag]\("([a-z0-9_-]+)"', src) + re.findall(r'name: "([a-z0-9_-]+)"', src)


def package_lists():
    """Destinos do pacote segundo scripts/package-release.sh (FILES) e .ps1 ($files)."""
    sh = read(PKG_SH)
    block = sh[sh.index("FILES=(") :]
    block = block[: block.index("\n)")]
    sh_dests = [m.group(1) for m in re.finditer(r'"[^"]*:([^"]+)"', block)]
    ps = read(PKG_PS)
    ps_dests = [m.group(1).replace("\\", "/") for m in re.finditer(r"@\(\"[^\"]*\", '([^']+)'\)", ps)]
    return sh_dests, ps_dests


def staged_tree():
    """Arquivos do pacote (relativos a raiz do repositorio/pacote): FILES, VERSION.txt e as pastas copiadas inteiras."""
    sh_dests, _ = package_lists()
    files = set(sh_dests) | {"VERSION.txt"}
    for sub in ("docs/mods-template", "docs/mods-examples"):
        for dirpath, _, names in os.walk(os.path.join(ROOT, sub)):
            for n in names:
                files.add(os.path.relpath(os.path.join(dirpath, n), ROOT).replace(os.sep, "/"))
    if os.path.exists(os.path.join(ROOT, "LICENSE")):
        files.add("LICENSE")
    return sorted(files)


def directory_paths(root):
    """Id de cada Directory -> caminho relativo a INSTALLDIR ('' para a propria pasta; None fora dela)."""
    parent, names = {}, {}
    for d in root.iter(NS + "Directory"):
        parent[d.get("Id")] = None
        names[d.get("Id")] = d.get("Name")
    for p in root.iter(NS + "Directory"):
        for c in p.findall(NS + "Directory"):
            parent[c.get("Id")] = p.get("Id")
    out = {}
    for did in parent:
        chain, cur = [], did
        while cur is not None:
            chain.append(cur)
            cur = parent[cur]
        chain.reverse()
        if "INSTALLDIR" not in chain:
            out[did] = None
        else:
            out[did] = "/".join(names[x] for x in chain[chain.index("INSTALLDIR") + 1 :])
    return out


def file_placements(root):
    """(origem relativa ao pacote, caminho instalado) de cada File do .wxs, pelo diretorio do componente."""
    dpath = directory_paths(root)
    pairs = []
    for ref in root.iter(NS + "DirectoryRef"):
        for comp in ref.findall(NS + "Component"):
            base = dpath.get(ref.get("Id"))
            for f in comp.findall(NS + "File"):
                m = re.search(r"StageDir\)/(.+)$", f.get("Source", ""))
                if not m or base is None:
                    continue
                rel = m.group(1)
                name = f.get("Name") or os.path.basename(rel)
                pairs.append((rel, f"{base}/{name}" if base else name))
    return pairs


def expected_install(rel, install):
    """True se o destino instalado de `rel` e o esperado (rusty-utils.exe tem 1 + N nomes em bin\\)."""
    if rel == "rusty-utils.exe":
        return install.startswith("bin/") and (install == "bin/rusty-utils.exe" or install[4:-4] in applet_names())
    return install == INSTALL_PATH.get(rel, rel)


def directory_parents(root):
    """Id de cada Directory -> id do pai (None no topo)."""
    par = {}
    for d in root.iter(NS + "Directory"):
        par.setdefault(d.get("Id"), None)
    for p in root.iter(NS + "Directory"):
        for c in p.findall(NS + "Directory"):
            par[c.get("Id")] = p.get("Id")
    return par


def local_app_dirs(root):
    """Ids das pastas criadas pelo MSI dentro de %LOCALAPPDATA% (tudo abaixo de LocalAppDataFolder, exceto ela)."""
    par = directory_parents(root)

    def under(did):
        cur = did
        while cur is not None:
            if cur == "LocalAppDataFolder":
                return True
            cur = par.get(cur)
        return False

    return sorted(d for d in par if d != "LocalAppDataFolder" and under(d))


def per_user_checks(root):
    """As regras de pacote por usuario que o light (ICE) cobrou na primeira rodada real (run 41645518227)."""
    # ICE38: todo Component tem um unico KeyPath, e ele e um valor do registro em HKCU (nunca um arquivo).
    bad = []
    for comp in root.iter(NS + "Component"):
        keys = [c for c in comp if c.get("KeyPath") == "yes"]
        if not (len(keys) == 1 and keys[0].tag == NS + "RegistryValue" and keys[0].get("Root") == "HKCU"):
            bad.append(comp.get("Id"))
    check("ICE38: todo Component tem como KeyPath um valor HKCU (nunca um arquivo)", not bad, str(bad[:5]))

    # ICE64: toda pasta criada dentro de %LOCALAPPDATA% tem um RemoveFolder (no componente que a usa).
    removed = {r.get("Directory") for r in root.iter(NS + "RemoveFolder")}
    user_dirs = local_app_dirs(root)
    missing = [d for d in user_dirs if d not in removed]
    check("ICE64: toda pasta criada em %LOCALAPPDATA% tem RemoveFolder", not missing, str(missing))
    rf_ids = [r.get("Id") for r in root.iter(NS + "RemoveFolder")]
    check("ids: RemoveFolder ids unicos", len(set(rf_ids)) == len(rf_ids))

    # ICE69: o atalho nao referencia um arquivo por [#id] (o arquivo poderia estar em outra feature).
    targets = [(s.get("Id"), s.get("Target") or "") for s in root.iter(NS + "Shortcut")]
    check("ICE69: nenhum atalho aponta para [#arquivo] (usa [INSTALLDIR]rterm.exe)",
          not [i for i, t in targets if "[#" in t], str([i for i, t in targets if "[#" in t]))

    # ICE03: textos de feature e atalho cabem nas colunas do MSI (255 caracteres).
    long_text = [(e.tag.replace(NS, "") + " " + (e.get("Id") or "") + " " + a)
                 for e in root.iter() if e.tag in (NS + "Feature", NS + "Shortcut")
                 for a in ("Title", "Description") if len(e.get(a) or "") > 255]
    check("ICE03: titulos e descricoes de feature e atalho com ate 255 caracteres", not long_text, str(long_text))


def condition_props(cond):
    """Nomes de propriedade numa Condition do Windows Installer (sem as strings entre aspas, sem as palavras-chave)."""
    bare = re.sub(r'"[^"]*"', "", cond)
    return {t for t in re.findall(r"[A-Za-z_][A-Za-z0-9_]*", bare) if t not in CONDITION_KEYWORDS}


def condition_checks(product, text):
    """Uma propriedade numa Condition que nao esta em <Property> nem e embutida vale vazio em silencio: pega o erro
    (uma condicao que nunca fica verdadeira) antes do light. A LaunchCondition so pode usar as embutidas e as
    propriedades que uma RegistrySearch preenche (WINBUILD: o build real, lido do registro)."""
    props = list(product.iter(NS + "Property"))
    defined = {p.get("Id") for p in props}
    searches = [(p.get("Id"), s) for p in props for s in p.findall(NS + "RegistrySearch")]
    searched = {pid for pid, _ in searches}
    used = set()
    for c in product.iter(NS + "Condition"):
        used |= condition_props(c.text or "")
    undefined = sorted(n for n in used if n not in defined and n not in BUILTIN_PROPS)
    check("Condition: toda propriedade numa Condition esta em <Property> ou e embutida", not undefined, str(undefined))
    launch = product.findall(NS + "Condition")
    launch_props = set()
    for c in launch:
        launch_props |= condition_props(c.text or "")
    check("LaunchCondition: existe, com Message, e so usa embutidas ou propriedades de RegistrySearch",
          bool(launch) and all(c.get("Message") for c in launch) and launch_props <= BUILTIN_PROPS | searched,
          str(sorted(launch_props - BUILTIN_PROPS - searched)))
    # WINBUILD tem de ler o build real (CurrentBuildNumber em HKLM\...\CurrentVersion, REG_SZ, Type raw); o WindowsBuild
    # do Windows Installer nao serve no runner (msiexec sem manifesto de compatibilidade).
    check("RegistrySearch: a versao do Windows vem de HKLM ...\\CurrentVersion\\CurrentBuildNumber (raw)",
          any(s.get("Root") == "HKLM" and s.get("Name") == "CurrentBuildNumber"
              and s.get("Key", "").endswith("Windows NT\\CurrentVersion") and s.get("Type") == "raw"
              for _, s in searches),
          str([(pid, s.attrib) for pid, s in searches]))
    # A condicao do candle (WixlBuild=0) e a que vai para o release; o texto exato fica conferido aqui.
    check("LaunchCondition (candle): Installed OR NOT WINBUILD OR WINBUILD >= 17763",
          "Installed OR NOT WINBUILD OR WINBUILD &gt;= 17763" in text)


def static_checks(root, text):
    product = root.find(NS + "Product")
    check("wxs: XML valido, com Product", product is not None)
    if product is None:
        return
    upgrade = product.get("UpgradeCode", "")
    check("wxs: Product Id=\"*\" (um ProductCode novo por versao)", product.get("Id") == "*")
    check("wxs: UpgradeCode no formato de GUID", bool(UUID_RE.match(upgrade)), upgrade)
    check("docs/INSTALL.md: traz o UpgradeCode do wxs", upgrade in read(INSTALL_DOC), f"{upgrade} ausente")
    pkg = product.find(NS + "Package")
    check("wxs: Package InstallScope=\"perUser\"", pkg is not None and pkg.get("InstallScope") == "perUser")
    check("wxs: sem a propriedade ALLUSERS (instalacao por usuario)", 'Id="ALLUSERS"' not in text)
    props = {p.get("Id"): p.get("Value") for p in product.findall(NS + "Property")}
    check("wxs: MSIINSTALLPERUSER=1", props.get("MSIINSTALLPERUSER") == "1")
    condition_checks(product, text)
    mu = product.find(NS + "MajorUpgrade")
    check("wxs: MajorUpgrade com DowngradeErrorMessage", mu is not None and bool(mu.get("DowngradeErrorMessage")))
    # Escrita so em HKCU (a RegistrySearch do build do Windows le HKLM, e so le).
    check("wxs: nenhum RegistryValue grava em HKLM (escrita so em HKCU)",
          not any(r.get("Root") == "HKLM" for r in root.iter(NS + "RegistryValue")))
    check("wxs: nenhum Guid=\"*\" (GUIDs fixos)", 'Guid="*"' not in text)

    comps = list(root.iter(NS + "Component"))
    guids = [c.get("Guid", "") for c in comps]
    cids = [c.get("Id") for c in comps]
    bad = [g for g in guids if not UUID_RE.match(g)]
    check("GUIDs: todo Component tem GUID bem formado", not bad, str(bad[:3]))
    dup = sorted({g for g in guids if guids.count(g) > 1})
    check("GUIDs: unicos entre componentes e diferentes do UpgradeCode", not dup and upgrade not in guids, str(dup[:3]))
    check("ids: Component ids unicos", len(set(cids)) == len(cids))
    fids = [f.get("Id") for f in root.iter(NS + "File")]
    check("ids: File ids unicos", len(set(fids)) == len(fids))
    dids = [d.get("Id") for d in root.iter(NS + "Directory")]
    check("ids: Directory ids unicos", len(set(dids)) == len(dids))
    per_user_checks(root)

    feat = {f.get("Id"): f for f in root.iter(NS + "Feature")}
    needed = ["Main", "SettingsTool", "Prompt", "Utils", "PathEnv", "ContextMenu", "StartMenu", "DesktopShortcut"]
    check("features: as oito features existem", all(n in feat for n in needed), str([n for n in needed if n not in feat]))
    if all(n in feat for n in needed):
        check("features: Main obrigatoria (Level 1, Absent disallow)",
              feat["Main"].get("Level") == "1" and feat["Main"].get("Absent") == "disallow")
        check("features: Desktop desligada por padrao (Level 0)", feat["DesktopShortcut"].get("Level") == "0")
        check("features: PathEnv sai com ADDTOPATH=0",
              any((c.text or "").strip() == 'ADDTOPATH="0"' and c.get("Level") == "0" for c in feat["PathEnv"].iter(NS + "Condition")))
    refs_all = {r.get("Id") for r in root.iter(NS + "ComponentRef")}
    check("features: todo Component entra numa feature", set(cids) <= refs_all,
          f"sem feature: {sorted(set(cids) - refs_all)[:5]}")
    main = feat.get("Main")
    main_refs = {r.get("Id") for r in main.iter(NS + "ComponentRef")} if main is not None else set()
    dll_comps = {}
    for comp in root.iter(NS + "Component"):
        for f in comp.findall(NS + "File"):
            m = re.search(r"StageDir\)/(.+)$", f.get("Source", ""))
            if m:
                dll_comps.setdefault(m.group(1), set()).add(comp.get("Id"))
    for dll in REQUIRED_DLLS:
        check(f"DLLs: {dll} tem componente na feature Main", bool(dll_comps.get(dll, set()) & main_refs),
              f"componentes de {dll}: {sorted(dll_comps.get(dll, set()))}")

    # Arquivos: origem no pacote, destino.
    refs = sorted(set(re.findall(r"StageDir\)/([^\"]+)", text)))
    tree = staged_tree()
    sh_dests, ps_dests = package_lists()
    check("pacote: package-release.sh e .ps1 listam os mesmos arquivos", sorted(set(sh_dests)) == sorted(set(ps_dests)),
          f"so .sh: {sorted(set(sh_dests) - set(ps_dests))}, so .ps1: {sorted(set(ps_dests) - set(sh_dests))}")
    check("pacote: os dois scripts copiam docs/mods-template (exemplo hello)",
          "mods-template" in read(PKG_SH) and "mods-template" in read(PKG_PS))
    missing = [r for r in refs if r not in tree]
    check("wxs: toda Source esta no layout do pacote", not missing, str(missing[:5]))
    not_in = [t for t in tree if t not in refs and t not in EXCLUDED and not t.startswith("docs/mods-examples/")]
    check("pacote: todo arquivo do pacote entra no MSI, ou esta em EXCLUDED", not not_in, str(not_in[:5]))
    check("EXCLUDED: cada entrada existe no pacote ou e a licenca ausente",
          all(e in tree or e == "LICENSE" for e in EXCLUDED))
    check("docs: INSTALL, MODDING (pt e en), MODS, WINDOWS-CHECKLIST e o exemplo hello estao no MSI",
          all(d in refs for d in REQUIRED_DOCS), str([d for d in REQUIRED_DOCS if d not in refs]))

    placements = file_placements(root)
    bad_place = [(rel, inst) for rel, inst in placements if not expected_install(rel, inst)]
    check("destinos: cada arquivo cai onde scripts/install.ps1 o colocaria", not bad_place, str(bad_place[:4]))
    got_utils = sorted(inst for rel, inst in placements if rel == "rusty-utils.exe")
    want_utils = sorted(["bin/rusty-utils.exe"] + [f"bin/{n}.exe" for n in applet_names()])
    check("destinos: rusty-utils.exe e um nome por applet (42 + o proprio)", got_utils == want_utils,
          f"{len(got_utils)} em vez de {len(want_utils)}")
    utils_names = sorted((f.get("Name") or "")[:-4] for f in root.iter(NS + "File") if (f.get("Id") or "").startswith("F_Util_"))
    check("utils: um componente por applet (utils/src/applets.rs)", utils_names == sorted(applet_names()),
          f"wxs {len(utils_names)}, codigo {len(applet_names())}")

    # Menu de contexto e atalho: iguais a scripts/install.ps1.
    ps = read(INSTALL_PS)
    menu_text = re.search(r"\$MenuText = '([^']+)'", ps)
    menu_key = re.search(r"\$MenuKeyName = '([^']+)'", ps)
    ps_args = re.search(r'\$PsArguments = "([^"]+)"', ps)
    subkeys = re.findall(r"'(Software\\Classes\\[^']+\\shell)'", ps)
    if not (menu_text and menu_key and ps_args and len(subkeys) == 3):
        check("install.ps1: constantes do menu lidas", False)
    else:
        check("install.ps1: constantes do menu lidas", True)
        want_cmd = '"[INSTALLDIR]rterm.exe" --cmd "powershell.exe ' + ps_args.group(1) + '"'
        values = list(root.iter(NS + "RegistryValue"))
        for sk in subkeys:
            key = f"{sk}\\{menu_key.group(1)}"
            default = [v for v in values if v.get("Key") == key and v.get("Name") in (None, "")]
            icon = [v for v in values if v.get("Key") == key and v.get("Name") == "Icon"]
            cmd = [v for v in values if v.get("Key") == key + "\\command"]
            check(f"menu: {key} com o texto de install.ps1",
                  bool(default) and default[0].get("Value") == menu_text.group(1))
            check(f"menu: {key} com o icone rterm.exe,0 (rusted)",
                  bool(icon) and icon[0].get("Value") == '"[INSTALLDIR]rterm.exe",0')
            got = cmd[0].get("Value") if cmd else None
            check(f"menu: {key}\\command igual ao de install.ps1", got == want_cmd, str(got))
    shortcuts = list(root.iter(NS + "Shortcut"))
    check("atalho: 'Rusty.lnk' (Name Rusty) no Menu Iniciar, como install.ps1",
          any(s.get("Name") == "Rusty" and s.get("Id") == "Sc_StartMenu" for s in shortcuts))

    # Versao do MSI: tabela (pelo build-msi.sh no Linux; no Windows, pelo build-msi.ps1) e constantes iguais nos scripts.
    for ver, want_pv in VERSION_VECTORS:
        out = product_version_run(ver)
        check(f"versao MSI: {ver} -> {want_pv}", out.returncode == 0 and out.stdout.strip() == want_pv,
              out.stderr.strip() or out.stdout.strip())
    for ver in VERSION_BAD:
        out = product_version_run(ver)
        check(f"versao MSI: {ver} e recusada", out.returncode != 0)
    pvs = [tuple(int(x) for x in pv.split(".")) for _, pv in VERSION_VECTORS]
    check("versao MSI: a tabela cresce de alpha a final", pvs == sorted(pvs) and len(set(pvs)) == len(pvs))
    sh_b, ps_b, ver_ps = read(BUILD_SH), read(BUILD_PS), read(VERSION_PS)
    check("versao MSI: .sh e msi-version.ps1 com a mesma tabela (100+k, 200+k, .300)",
          "100 + k" in sh_b and "200 + k" in sh_b and ".300" in sh_b
          and "100 + $k" in ver_ps and "200 + $k" in ver_ps and '.300"' in ver_ps)

    # build-msi.ps1: a saida do candle e do light vai para target\msi-smoke, e a pasta existe antes do WiX rodar
    # (o CI envia essa pasta como artefato quando o MSI falha).
    mk = ps_b.find("New-Item -ItemType Directory -Force -Path $LogDir")
    check("build-msi.ps1: logs do candle e do light em target\\msi-smoke, criados antes do WiX",
          "target\\msi-smoke" in ps_b and 0 <= mk < ps_b.find("Find-WixTool 'candle'")
          and "candle.log" in ps_b and "light.log" in ps_b and "Invoke-Wix $light" in ps_b)

    # Nenhum script de build ou de pacote gera GUID.
    for path in (BUILD_SH, BUILD_PS, PKG_SH, PKG_PS):
        check(f"GUID: {os.path.basename(path)} nao gera GUID",
              not re.search(r"uuidgen|NewGuid|New-Guid|uuid4|uuid\.", read(path)))


def dynamic_checks(root, text):
    wixl, msiinfo, msiextract = shutil.which("wixl"), shutil.which("msiinfo"), shutil.which("msiextract")
    if not (wixl and msiinfo and msiextract):
        skip("MSI: build com wixl, msiinfo e msiextract", "faltam wixl/msiinfo/msiextract (apt-get install wixl msitools)")
        return
    shutil.rmtree(WORK, ignore_errors=True)
    stage = os.path.join(WORK, "stage")
    rels = [r for r in staged_tree() if not r.startswith("scripts/") and r != "LICENSE" and not r.startswith("docs/mods-examples/")]
    for rel in rels:
        path = os.path.join(stage, rel)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8") as f:
            f.write(f"placeholder {rel}\n")
    outs = [os.path.join(WORK, "a.msi"), os.path.join(WORK, "b.msi")]
    for out in outs:
        r = subprocess.run(["bash", BUILD_SH, "0.1.0-alpha.1", stage, out], capture_output=True, text=True)
        if not check(f"MSI: build-msi.sh monta {os.path.basename(out)}", r.returncode == 0,
                     (r.stdout + r.stderr)[-400:]):
            return

    def export(msi, table):
        """Linhas (sem o cabecalho de 3 linhas do msiinfo: nomes, tipos e o nome da tabela) ou None."""
        r = subprocess.run([msiinfo, "export", msi, table], capture_output=True, text=True)
        if r.returncode != 0:
            return None
        return [line for line in r.stdout.splitlines()[3:] if line.strip()]

    tables = ["Component", "Feature", "File", "Registry", "Shortcut", "Directory", "LaunchCondition", "Property"]
    for t in tables:
        check(f"MSI: tabela {t} presente", export(outs[0], t) is not None)
    check("MSI: GUIDs de componente iguais em duas montagens", export(outs[0], "Component") == export(outs[1], "Component"))
    check("MSI: features iguais em duas montagens", export(outs[0], "Feature") == export(outs[1], "Feature"))
    props = "\n".join(export(outs[0], "Property") or [])
    m = re.search(r"UpgradeCode\t\{([^}]+)\}", props)
    upgrade = ET.fromstring(text.encode("utf-8")).find(NS + "Product").get("UpgradeCode", "")
    check("MSI: UpgradeCode igual ao do wxs", bool(m) and m.group(1) == upgrade)
    check("MSI: ProductVersion 0.1.0.1 (alpha.1)", "ProductVersion\t0.1.0.1" in props)
    feat_rows = [line.split("\t") for line in (export(outs[0], "Feature") or [])]
    desk = [r for r in feat_rows if r and r[0] == "DesktopShortcut"]
    check("MSI: feature DesktopShortcut com Level 0", bool(desk) and desk[0][5] == "0")
    lc = "\n".join(export(outs[0], "LaunchCondition") or [])
    # O wixl nao compila a RegistrySearch: a condicao dele e a de VersionNT (ver rusty.wxs); a do candle e checada
    # no texto do .wxs (condition_checks).
    check("MSI (wixl): condicao de Windows (VersionNT >= 603; o candle usa o build do registro)", "VersionNT >= 603" in lc,
          lc)
    reg_keys = {line.split("\t")[2] for line in (export(outs[0], "Registry") or [])}
    check("MSI: chaves HKCU do menu de contexto (3) e Software\\Rusty",
          all(k in reg_keys for k in ("Software\\Classes\\Directory\\shell\\Rusty",
                                      "Software\\Classes\\Directory\\Background\\shell\\Rusty",
                                      "Software\\Classes\\Drive\\shell\\Rusty", "Software\\Rusty")))
    check("MSI: atalho Rusty no Menu Iniciar (ProgramMenuFolder)",
          any(line.split("\t")[:2] == ["Sc_StartMenu", "ProgramMenuFolder"] for line in (export(outs[0], "Shortcut") or [])))
    # ICE64 no lado do MSI: uma linha de RemoveFile (sem nome de arquivo) por pasta criada em %LOCALAPPDATA%.
    rf_dirs = sorted(f[3] for f in (line.split("\t") for line in (export(outs[0], "RemoveFile") or []))
                     if len(f) >= 4 and f[2] == "")
    check("MSI: RemoveFile tem uma linha por pasta criada em %LOCALAPPDATA%",
          rf_dirs == local_app_dirs(ET.fromstring(text.encode("utf-8"))), str(rf_dirs))

    # msiextract: a arvore instalada e a esperada, e cada arquivo tem o conteudo da sua origem.
    ext = os.path.join(WORK, "extract")
    os.makedirs(ext)
    r = subprocess.run([msiextract, "-C", ext, outs[0]], capture_output=True, text=True)
    if not check("MSI: msiextract abre o pacote", r.returncode == 0, r.stderr[-300:]):
        return
    base = os.path.join(ext, "Programs", "Rusty")
    installed = {}
    for dirpath, _, names in os.walk(base):
        for n in names:
            installed[os.path.relpath(os.path.join(dirpath, n), base).replace(os.sep, "/")] = os.path.join(dirpath, n)
    placements = file_placements(ET.fromstring(text.encode("utf-8")))
    want = {inst: rel for rel, inst in placements}
    missing = sorted(set(want) - set(installed))
    extra = sorted(set(installed) - set(want))
    check("MSI: arvore instalada = a do wxs (msiextract)", not missing and not extra,
          f"faltam {missing[:4]}, sobram {extra[:4]}")
    wrong = []
    for inst, rel in want.items():
        if inst in installed:
            with open(installed[inst], "rb") as a, open(os.path.join(stage, rel), "rb") as b:
                if a.read() != b.read():
                    wrong.append(inst)
    check("MSI: cada arquivo instalado tem o conteudo da sua origem", not wrong, str(wrong[:4]))
    for dll in REQUIRED_DLLS:
        check(f"MSI: {dll} instalado ao lado do rterm.exe", dll in installed)


def main():
    if not os.path.exists(WXS):
        check("wxs: installer/rusty.wxs existe", False)
        return 1
    text = read(WXS)
    try:
        root = ET.fromstring(text.encode("utf-8"))
    except ET.ParseError as e:
        check("wxs: XML valido", False, str(e))
        return 1
    static_checks(root, text)
    dynamic_checks(ROOT, text)
    failed = [n for n, ok in results if ok is False]
    passed = sum(1 for _, ok in results if ok)
    skipped = sum(1 for _, ok in results if ok is None)
    print(f"msi-check: {passed} PASS, {len(failed)} FAIL, {skipped} SKIP")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
