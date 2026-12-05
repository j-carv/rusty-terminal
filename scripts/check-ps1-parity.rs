// Conferencia estatica entre os scripts .sh (o gate de verdade, Linux + Wine) e os .ps1 (Windows
// nativo, que nao rodam aqui). Compilado e executado por scripts/check-ps1-parity.sh.
//
//   1. Pares: todo scripts/X.sh tem um scripts/X.ps1 (menos os exemptos), e o verify.ps1 da raiz
//      chama scripts\verify.ps1.
//   2. Passos do gate: cada `step` de verify.sh tem o `Invoke-Step` correspondente, na mesma ordem,
//      com os mesmos argumentos do cargo, o mesmo RUSTFLAGS e a mesma regra de pureza do nucleo.
//   3. Limiares: numeros (1048576, 921600, 1572864, 10%, 2000, 8/3/2...) e nomes de variaveis de
//      ambiente e argumentos que precisam aparecer dos dois lados; numeros de 4+ digitos do .sh
//      precisam existir no .ps1.
//   4. Lint de sintaxe do PowerShell (grosseiro, so ASCII + estrutura): aspas, chaves, parenteses e
//      colchetes balanceados; sem bashismos nem operadores so do PowerShell 7 (&&, ||, ??, ?., ternario,
//      -Parallel...); `$ErrorActionPreference = 'Stop'`; `exit` explicito no fim; $LASTEXITCODE
//      depois de comando nativo; funcoes e cmdlets conhecidos; lib.ps1 carregado quando usado.
//
// Uso: check-ps1-parity [raiz-do-repo] | --self-test
// Sem dependencias (so std).
use std::fs;
use std::path::Path;
use std::process::exit;

const LINUX_ONLY_STEPS: &[&str] = &["build-native", "test-native", "clippy-native", "check-ps1-parity"];
const STEP_RENAMES: &[(&str, &str)] = &[
    ("build-windows-release", "build-release"),
    ("test-windows", "test"),
    ("clippy-windows", "clippy"),
];
/// Scripts sem equivalente: dependem de Xvfb/ImageMagick/Wine, ou so rodam no Linux (este checador).
const SH_WITHOUT_PS1: &[&str] = &["screenshot.sh", "check-ps1-parity.sh"];
/// Scripts .ps1 do gate (os que tem .sh) e o verify.ps1: precisam de `exit` explicito etc.
const GATE_PS1: &[&str] = &[
    "verify", "check-deps", "check-ram", "check-ram-splits", "check-size", "bench", "bench-idle",
    "bench-startup", "bench-flood", "stress", "test-luau-engine",
];
/// Cada .sh e os .ps1 que juntos fazem o mesmo trabalho.
const GROUPS: &[(&str, &[&str])] = &[
    ("verify", &["verify"]),
    ("check-deps", &["check-deps"]),
    ("check-ram", &["check-ram"]),
    ("check-ram-splits", &["check-ram-splits"]),
    ("check-size", &["check-size"]),
    ("bench", &["bench", "bench-latency"]),
    ("bench-idle", &["bench-idle"]),
    ("bench-startup", &["bench-startup"]),
    ("bench-flood", &["bench-flood"]),
    ("stress", &["stress"]),
    ("test-luau-engine", &["test-luau-engine"]),
];
/// Literais que precisam aparecer no .sh E no .ps1 do grupo (limiares e argumentos).
const NEEDLES: &[(&str, &[&str])] = &[
    ("verify", &["-D warnings", "RUSTFLAGS"]),
    ("check-size", &["1048576", "921600", "1572864", "rterm.exe", "rusty-utils.exe"]),
    (
        "check-ram",
        &["110 / 100", "--measure-ram 2000", "BENCHMARKS.md", "working_set_kb", "private_kb", "RAM_ARGS"],
    ),
    ("check-ram-splits", &["M8-splits", "--measure-ram 5000", "--cmd cmd.exe", "--split right=cmd.exe", "--tab cmd.exe", "RAM_ARGS"]),
    ("check-deps", &["DEPS.md", "Cargo.toml", "dev-|build-", "dependencies"]),
    ("bench", &["--measure-ram 2000", "BENCHMARKS.md", "BENCH_QUICK", "BENCH_THROUGHPUT", "STARTUP_RUNS", "FLOOD_MB", "BENCH_LABEL", "BENCH_QUIET", "RTERM_LATENCY_LOG", "RTERM_KEYECHO_EVENTS", "--test throughput", "keys.txt"]),
    ("bench-idle", &["IDLE_SECS", "IDLE_TAIL", "IDLE_MAX", "20000", "blur", "RTERM_PERF_LOG", "uiping", "run_ms", "msgs_per_s"]),
    ("bench-startup", &["--measure-ram 1200", "RTERM_STARTUP_LOG", "BENCH_STARTUP_ARGS", "BENCH_QUIET", "first-frame", "first-output-frame"]),
    ("bench-flood", &["FLOOD_MB", "FLOOD_BLOCK", "FLOOD_HOLD", "FLOOD_CAP", "FLOOD_KEYS", "65536", "600", "20000", "RTERM_PERF_LOG", "RTERM_INPUT_LOG", "uiping"]),
    ("test-luau-engine", &["build-luau", "rusty-luau.dll", "test_engine.cpp", "-Werror"]),
    ("stress", &["--test-threads=4", "--test-threads=1", "stress_core", "stress_window", "RTERM_STRESS_FULL", "RTERM_STRESS_EXE", "a_copydata_flood", "--ignored", "nucleo", "janela", "bugs", "release", "tudo"]),
];
/// Variaveis de ambiente do .sh que nao fazem sentido no Windows.
const ENV_EXEMPT: &[&str] = &["CHECK_DISPLAY", "SCREENSHOT_DISPLAY", "KEYECHO_WINEPREFIX"];
/// Numeros de 4+ digitos do .sh que so existem por causa do Wine/Xvfb.
const NUM_EXEMPT: &[&str] = &["1280", "9999"];
/// Cmdlets e comandos que os scripts do gate podem usar; qualquer outro `Verbo-Nome` e erro de digitacao
/// ate prova em contrario (acrescente aqui depois de conferir que existe no PowerShell 5.1).
const KNOWN_CMDLETS: &[&str] = &[
    "Add-Content", "ForEach-Object", "Get-ChildItem", "Get-Command", "Get-Content", "Get-Date", "Get-Item",
    "New-Item", "New-Object", "Out-File", "Out-Null", "Out-String", "Pop-Location", "Push-Location", "Remove-Item",
    "Select-Object", "Select-String", "Set-Content", "Set-Location", "Sort-Object", "Split-Path", "Start-Process",
    "Start-Sleep", "Test-Path", "Where-Object", "Write-Host", "Join-Path",
];
const NATIVE_COMMANDS: &[&str] = &["cargo", "rustc", "git", "python", "python3", "py", "cmd", "cmd.exe", "wine"];
const LOGGED_KEYWORDS: &[&str] = &["Invoke-Step", "Invoke-Run", "Invoke-Logged"];

struct Report {
    errors: Vec<String>,
    checks: usize,
}

impl Report {
    fn check(&mut self, ok: bool, msg: impl FnOnce() -> String) {
        self.checks += 1;
        if !ok {
            self.errors.push(msg());
        }
    }
}

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    if arg == "--self-test" {
        exit(if self_test() { 0 } else { 1 });
    }
    let mut r = Report { errors: Vec::new(), checks: 0 };
    check_repo(Path::new(&arg), &mut r);
    if r.errors.is_empty() {
        println!("check-ps1-parity: ok ({} verificacoes)", r.checks);
        return;
    }
    for e in &r.errors {
        eprintln!("check-ps1-parity: {e}");
    }
    eprintln!("check-ps1-parity: {} problema(s) em {} verificacoes", r.errors.len(), r.checks);
    exit(1);
}

fn read(root: &Path, rel: &str, r: &mut Report) -> String {
    match fs::read_to_string(root.join(rel)) {
        Ok(s) => s,
        Err(e) => {
            r.errors.push(format!("{rel}: nao foi possivel ler ({e})"));
            String::new()
        }
    }
}

fn check_repo(root: &Path, r: &mut Report) {
    check_pairs(root, r);
    let verify_sh = read(root, "scripts/verify.sh", r);
    let verify_ps = read(root, "scripts/verify.ps1", r);
    check_steps(&verify_sh, &verify_ps, r);
    check_purity(&verify_sh, &verify_ps, r);
    check_groups(root, r);
    check_ram_limits(root, r);
    check_lint_all(root, r);
}

// ---------------------------------------------------------------------------------------------
// 1. pares de arquivos

fn list_ext(root: &Path, dir: &str, ext: &str) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(root.join(dir))
        .map(|d| d.flatten().filter_map(|e| e.file_name().into_string().ok()).collect())
        .unwrap_or_default();
    v.retain(|n| n.ends_with(ext));
    v.sort();
    v
}

fn check_pairs(root: &Path, r: &mut Report) {
    for sh in list_ext(root, "scripts", ".sh") {
        if SH_WITHOUT_PS1.contains(&sh.as_str()) {
            continue;
        }
        let ps = format!("{}.ps1", sh.trim_end_matches(".sh"));
        r.check(root.join("scripts").join(&ps).exists(), || format!("scripts/{sh} nao tem scripts/{ps}"));
    }
    let wrapper = read(root, "verify.ps1", r);
    r.check(wrapper.contains("scripts\\verify.ps1"), || "verify.ps1 da raiz nao chama scripts\\verify.ps1".into());
    r.check(wrapper.contains("exit $LASTEXITCODE"), || "verify.ps1 da raiz nao repassa $LASTEXITCODE".into());
    let wrapper_sh = read(root, "verify.sh", r);
    r.check(wrapper_sh.contains("scripts/verify.sh"), || "verify.sh da raiz nao chama scripts/verify.sh".into());
}

// ---------------------------------------------------------------------------------------------
// 2. passos do gate

/// Linha sem comentario (so comentarios de linha inteira e `  # ...` depois de espaco, fora de aspas).
fn strip_sh_comment(line: &str) -> String {
    let (mut single, mut double, mut prev) = (false, false, ' ');
    for (i, c) in line.char_indices() {
        match c {
            '\'' if !double => single = !single,
            '"' if !single => double = !double,
            '#' if !single && !double && (prev.is_whitespace() || i == 0) => return line[..i].trim_end().to_string(),
            _ => {}
        }
        prev = c;
    }
    line.to_string()
}

fn sh_code(src: &str) -> Vec<String> {
    src.lines().map(strip_sh_comment).filter(|l| !l.trim().is_empty()).collect()
}

/// (nome, resto da linha) de cada `step nome comando...` do verify.sh.
fn sh_steps(sh: &str) -> Vec<(String, String)> {
    sh_code(sh)
        .iter()
        .filter_map(|l| l.trim().strip_prefix("step "))
        .map(|rest| {
            let (name, cmd) = rest.split_once(' ').unwrap_or((rest, ""));
            (name.to_string(), cmd.trim().to_string())
        })
        .collect()
}

/// (nome, texto do passo ate o proximo Invoke-Step) de cada `Invoke-Step 'nome'` do verify.ps1.
fn ps_steps(ps: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in ps.lines() {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix("Invoke-Step '") {
            if let Some((name, tail)) = rest.split_once('\'') {
                out.push((name.to_string(), tail.to_string()));
                continue;
            }
        }
        if t.starts_with("Write-Host ''") {
            break;
        }
        if let Some(last) = out.last_mut() {
            if !t.starts_with('#') {
                last.1.push('\n');
                last.1.push_str(line);
            }
        }
    }
    out
}

fn tokens(s: &str, drop: &[&str]) -> Vec<String> {
    s.replace(['{', '}', '"'], " ")
        .split_whitespace()
        .filter(|t| !drop.contains(t))
        .map(str::to_string)
        .collect()
}

fn check_steps(sh: &str, ps: &str, r: &mut Report) {
    let sh_steps = sh_steps(sh);
    let ps_steps = ps_steps(ps);
    let mut want: Vec<(String, String)> = Vec::new();
    for (name, cmd) in &sh_steps {
        if LINUX_ONLY_STEPS.contains(&name.as_str()) {
            continue;
        }
        let ps_name = STEP_RENAMES.iter().find(|(from, _)| from == name).map_or(name.as_str(), |(_, to)| to);
        want.push((ps_name.to_string(), cmd.clone()));
    }
    let names_want: Vec<&str> = want.iter().map(|(n, _)| n.as_str()).collect();
    let names_have: Vec<&str> = ps_steps.iter().map(|(n, _)| n.as_str()).collect();
    r.check(names_want == names_have, || format!("passos do gate diferentes: verify.sh (sem os so-Linux) = {names_want:?}, verify.ps1 = {names_have:?}"));
    for (name, cmd) in &want {
        let Some((_, body)) = ps_steps.iter().find(|(n, _)| n == name) else { continue };
        check_step_body(name, cmd, body, r);
    }
    r.check(sh.contains("RUSTFLAGS=\"-D warnings\"") && ps.contains("$env:RUSTFLAGS = '-D warnings'"), || "RUSTFLAGS diferente entre verify.sh e verify.ps1".into());
}

fn check_step_body(name: &str, sh_cmd: &str, ps_body: &str, r: &mut Report) {
    if sh_cmd.starts_with("cargo ") {
        let a = tokens(sh_cmd, &["--target", "$WIN"]);
        let first = ps_body.lines().next().unwrap_or("");
        let b = tokens(first, &["@targetArgs"]);
        r.check(a == b, || format!("passo {name}: cargo diferente: sh = {a:?}, ps1 = {b:?}"));
    } else if let Some(args) = sh_cmd.strip_prefix("cargo_release ") {
        // The release build goes through the same helper on both sides (lib.sh, lib.ps1).
        let a = tokens(args, &["--target", "$WIN"]);
        let first = ps_body.lines().next().unwrap_or("");
        let b = first.split_once("Invoke-CargoRelease ").map(|(_, rest)| tokens(rest, &["@targetArgs"]));
        r.check(Some(&a) == b.as_ref(), || format!("passo {name}: build de release diferente: sh = {a:?}, ps1 = {b:?}"));
    } else if let Some(stem) = sh_cmd.strip_prefix("scripts/").and_then(|s| s.strip_suffix(".sh")) {
        r.check(ps_body.contains(&format!("{stem}.ps1")), || format!("passo {name}: verify.ps1 nao chama {stem}.ps1"));
    } else if sh_cmd.starts_with("python3 -I scripts/") {
        let script = sh_cmd.rsplit('/').next().unwrap_or("");
        r.check(ps_body.contains(script) && ps_body.contains(" -I "), || format!("passo {name}: verify.ps1 nao roda {script} com -I"));
    } else if name == "check-core-purity" {
        r.check(ps_body.contains("Test-CorePurity"), || "passo check-core-purity: verify.ps1 sem Test-CorePurity".into());
    } else {
        r.check(false, || format!("passo {name}: comando do verify.sh nao reconhecido pelo checador: {sh_cmd}"));
    }
}

/// Alternativas de `unsafe|windows|win32` no grep do .sh e no Select-String do .ps1.
fn check_purity(sh: &str, ps: &str, r: &mut Report) {
    let pick = |text: &str, key: &str| -> Option<String> {
        let at = text.find(key)?;
        let rest = &text[at + key.len()..];
        let start = rest.find('\'')? + 1;
        let end = start + rest[start..].find('\'')?;
        Some(rest[start..end].replace("\\b(", "").replace(")\\b", ""))
    };
    let a = pick(sh, "grep -rnwiE ");
    let b = pick(ps, "Select-String -Pattern ");
    r.check(a.is_some() && a == b, || format!("pureza do nucleo: padrao sh = {a:?}, ps1 = {b:?}"));
    for (what, text) in [("verify.sh", sh), ("verify.ps1", ps)] {
        r.check(text.replace('\\', "").contains("forbid(unsafe_code)") && text.contains("mod.rs"), || format!("{what}: sem a checagem de #![forbid(unsafe_code)] em src/core/mod.rs"));
        r.check(text.contains("src/core") || text.contains("src\\core"), || format!("{what}: pureza nao olha src/core"));
    }
}

// ---------------------------------------------------------------------------------------------
// 3. limiares

fn code_text(src: &str, is_ps: bool) -> String {
    let lines: Vec<String> = if is_ps {
        src.lines().filter(|l| !l.trim_start().starts_with('#')).map(str::to_string).collect()
    } else {
        sh_code(src)
    };
    lines.join("\n")
}

/// Corridas de `min_digits` ou mais digitos que nao fazem parte de um identificador (x86_64, utf8).
fn numbers(text: &str, min_digits: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut ident = false;
    for c in text.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_digit() {
            if cur.is_empty() && ident {
                cur.push('_'); // marca: dentro de um identificador
            }
            cur.push(c);
            continue;
        }
        if cur.len() >= min_digits && !cur.starts_with('_') {
            out.push(cur.clone());
        }
        cur.clear();
        ident = c.is_alphabetic() || c == '_';
    }
    out.sort();
    out.dedup();
    out
}

/// Nomes de variavel de ambiente do .sh que o usuario ou outro script define.
fn env_names(sh: &str) -> Vec<String> {
    let prefixes = ["RTERM_", "BENCH_", "FLOOD_", "IDLE_", "STARTUP_", "KEYECHO_", "CHECK_", "SCREENSHOT_"];
    let exact = ["EXE", "UTILS_EXE", "RAM_ARGS", "MILESTONE"];
    let mut out: Vec<String> = Vec::new();
    for word in sh.split(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')) {
        let ok = exact.contains(&word) || prefixes.iter().any(|p| word.starts_with(p) && word.len() > p.len());
        if ok && !ENV_EXEMPT.contains(&word) {
            out.push(word.to_string());
        }
    }
    out.sort();
    out.dedup();
    out
}

fn check_groups(root: &Path, r: &mut Report) {
    let lib_ps = read(root, "scripts/lib.ps1", r);
    for (sh_stem, ps_stems) in GROUPS {
        let sh = read(root, &format!("scripts/{sh_stem}.sh"), r);
        let mut ps = String::new();
        for s in *ps_stems {
            ps.push_str(&read(root, &format!("scripts/{s}.ps1"), r));
            ps.push('\n');
        }
        ps.push_str(&lib_ps);
        let (sh_c, ps_c) = (code_text(&sh, false), code_text(&ps, true));
        for (g, needles) in NEEDLES {
            if g != sh_stem {
                continue;
            }
            for n in *needles {
                r.check(sh_c.contains(n), || format!("{sh_stem}.sh nao contem '{n}' (tabela do checador desatualizada?)"));
                r.check(ps_c.contains(n), || format!("{sh_stem}: o(s) .ps1 {ps_stems:?} nao contem '{n}', que o .sh usa"));
            }
        }
        for n in numbers(&sh_c, 4) {
            if !NUM_EXEMPT.contains(&n.as_str()) {
                r.check(ps_c.contains(&n), || format!("{sh_stem}: numero {n} do .sh nao aparece no(s) .ps1"));
            }
        }
        for n in env_names(&sh_c) {
            r.check(ps_c.contains(&n), || format!("{sh_stem}: variavel {n} do .sh nao aparece no(s) .ps1"));
        }
    }
}

/// ram-limits.txt e compartilhado; os .ps1 nao podem ter limite proprio escrito a mao.
fn check_ram_limits(root: &Path, r: &mut Report) {
    for (what, lib) in [("lib.sh", read(root, "scripts/lib.sh", r)), ("lib.ps1", read(root, "scripts/lib.ps1", r))] {
        r.check(lib.contains("Milestone atual") && lib.contains("ram-limits.txt"), || format!("{what}: sem a leitura do milestone atual e de ram-limits.txt"));
    }
    let limits = read(root, "scripts/ram-limits.txt", r);
    let ps = read(root, "scripts/check-ram.ps1", r);
    for line in limits.lines().filter(|l| !l.trim_start().starts_with('#') && !l.trim().is_empty()) {
        let limit = line.split_whitespace().nth(1).unwrap_or("");
        r.check(!ps.contains(limit), || format!("check-ram.ps1 repete o limite {limit} de ram-limits.txt em vez de le-lo"));
    }
}

// ---------------------------------------------------------------------------------------------
// 4. lint do PowerShell

struct Lexed {
    /// O codigo com comentarios removidos e o conteudo das strings trocado por `""` / `''`;
    /// as quebras de linha continuam nas mesmas linhas.
    code: String,
    errors: Vec<String>,
}

enum Ctx {
    Dq,
    Sub(usize),
}

fn matching(open: char) -> char {
    match open {
        '(' => ')',
        '{' => '}',
        _ => ']',
    }
}

/// Analisador lexico minimo: comentarios (`#`, `<# #>`), strings (`'..'`, `".."` com `$( )`
/// dentro, here-strings), `${var}`, crase, e a pilha de ( { [.
fn lex(src: &str) -> Lexed {
    let ch: Vec<char> = src.chars().collect();
    let (mut i, mut line) = (0usize, 1usize);
    let (mut code, mut errors) = (String::new(), Vec::new());
    let mut brackets: Vec<(char, usize)> = Vec::new();
    let mut ctx: Vec<Ctx> = Vec::new();
    let at = |i: usize, k: usize| ch.get(i + k).copied().unwrap_or('\0');
    while i < ch.len() {
        let c = ch[i];
        if c == '\n' {
            line += 1;
            code.push('\n');
            i += 1;
            continue;
        }
        if matches!(ctx.last(), Some(Ctx::Dq)) {
            match c {
                '`' => {
                    if at(i, 1) == '\n' {
                        line += 1;
                        code.push('\n');
                    }
                    i += 2;
                }
                '"' if at(i, 1) == '"' => i += 2,
                '"' => {
                    ctx.pop();
                    code.push('"');
                    i += 1;
                }
                '$' if at(i, 1) == '(' => {
                    ctx.push(Ctx::Sub(brackets.len()));
                    brackets.push(('(', line));
                    code.push_str("$(");
                    i += 2;
                }
                '$' if at(i, 1) == '{' => i = skip_braced_var(&ch, i, line, &mut errors),
                _ => i += 1,
            }
            continue;
        }
        match c {
            '<' if at(i, 1) == '#' => i = skip_block_comment(&ch, i, &mut line, &mut errors),
            '#' if i == 0 || !(ch[i - 1].is_alphanumeric() || ch[i - 1] == '$') => {
                while i < ch.len() && ch[i] != '\n' {
                    i += 1;
                }
            }
            '@' if (at(i, 1) == '\'' || at(i, 1) == '"') && at(i, 2) == '\n' => {
                i = skip_here_string(&ch, i, &mut line, &mut code, &mut errors);
            }
            '\'' => i = skip_single(&ch, i, &mut line, &mut code, &mut errors),
            '"' => {
                ctx.push(Ctx::Dq);
                code.push('"');
                i += 1;
            }
            '`' => {
                if at(i, 1) == '\n' {
                    line += 1;
                    code.push('\n');
                } else {
                    code.push_str("  ");
                }
                i += 2;
            }
            '$' if at(i, 1) == '{' => {
                code.push_str("$v");
                i = skip_braced_var(&ch, i, line, &mut errors);
            }
            '(' | '{' | '[' => {
                brackets.push((c, line));
                code.push(c);
                i += 1;
            }
            ')' | '}' | ']' => {
                match brackets.pop() {
                    Some((open, _)) if matching(open) == c => {}
                    Some((open, l)) => errors.push(format!("linha {line}: '{c}' fecha '{open}' aberto na linha {l}")),
                    None => errors.push(format!("linha {line}: '{c}' sem abertura")),
                }
                if let Some(Ctx::Sub(depth)) = ctx.last() {
                    if brackets.len() == *depth && c == ')' {
                        ctx.pop();
                    }
                }
                code.push(c);
                i += 1;
            }
            _ => {
                code.push(c);
                i += 1;
            }
        }
    }
    if matches!(ctx.last(), Some(Ctx::Dq)) {
        errors.push("string com aspas duplas sem fechar".into());
    }
    if matches!(ctx.last(), Some(Ctx::Sub(_))) {
        errors.push("subexpressao $( ) sem fechar".into());
    }
    for (open, l) in brackets {
        errors.push(format!("linha {l}: '{open}' nunca fechado"));
    }
    Lexed { code, errors }
}

fn skip_braced_var(ch: &[char], mut i: usize, line: usize, errors: &mut Vec<String>) -> usize {
    let start = line;
    i += 2;
    while i < ch.len() && ch[i] != '}' && ch[i] != '\n' {
        i += 1;
    }
    if i >= ch.len() || ch[i] != '}' {
        errors.push(format!("linha {start}: ${{ sem fechar na mesma linha"));
        return i;
    }
    i + 1
}

fn skip_block_comment(ch: &[char], mut i: usize, line: &mut usize, errors: &mut Vec<String>) -> usize {
    let start = *line;
    i += 2;
    while i < ch.len() {
        if ch[i] == '#' && ch.get(i + 1) == Some(&'>') {
            return i + 2;
        }
        if ch[i] == '\n' {
            *line += 1;
        }
        i += 1;
    }
    errors.push(format!("linha {start}: comentario <# sem #>"));
    i
}

fn skip_single(ch: &[char], mut i: usize, line: &mut usize, code: &mut String, errors: &mut Vec<String>) -> usize {
    let start = *line;
    code.push('\'');
    i += 1;
    while i < ch.len() {
        match ch[i] {
            '\'' if ch.get(i + 1) == Some(&'\'') => i += 2,
            '\'' => {
                code.push('\'');
                return i + 1;
            }
            '\n' => {
                *line += 1;
                code.push('\n');
                i += 1;
            }
            _ => i += 1,
        }
    }
    errors.push(format!("linha {start}: string com aspas simples sem fechar"));
    i
}

fn skip_here_string(ch: &[char], mut i: usize, line: &mut usize, code: &mut String, errors: &mut Vec<String>) -> usize {
    let (start, quote) = (*line, ch[i + 1]);
    code.push_str("''");
    i += 3;
    *line += 1;
    code.push('\n');
    let mut col0 = true;
    while i < ch.len() {
        if col0 && ch[i] == quote && ch.get(i + 1) == Some(&'@') {
            return i + 2;
        }
        col0 = ch[i] == '\n';
        if ch[i] == '\n' {
            *line += 1;
            code.push('\n');
        }
        i += 1;
    }
    errors.push(format!("linha {start}: here-string sem {quote}@ no comeco de uma linha"));
    i
}

const PS7_ONLY: &[&str] = &["&&", "||", "??", "?.", "?[", "-Parallel", "-ThrottleLimit", "-AsHashtable", "utf8NoBOM", "utf8BOM", "Join-String", "Get-Error", "Start-ThreadJob", "-NoProxy", "-SkipHttpErrorCheck"];
// `$((` nao entra: no PowerShell e a subexpressao `$( (expr).Prop )` valida (build-luau.ps1 usa).
const BASHISMS: &[&str] = &["/dev/null", ";;", "$@", "set -e", "#!/"];
const BASH_LINE_START: &[&str] = &["fi", "then", "done", "esac", "elif", "local", "export", "source", "unset", "echo -e", "[ -"];

fn lint_line(n: usize, line: &str, errors: &mut Vec<String>) {
    for p in PS7_ONLY {
        if line.contains(p) {
            errors.push(format!("linha {n}: '{p}' so existe no PowerShell 7 ou e bashismo"));
        }
    }
    for p in BASHISMS {
        if line.contains(p) {
            errors.push(format!("linha {n}: bashismo '{p}'"));
        }
    }
    let t = line.trim();
    for p in BASH_LINE_START {
        if t == *p || t.starts_with(&format!("{p} ")) {
            errors.push(format!("linha {n}: comeca com o bashismo '{p}'"));
        }
    }
    if t.starts_with("[[ ") || line.contains(" [[ ") || t.ends_with(" ]]") || line.contains(" ]]; ") {
        errors.push(format!("linha {n}: bashismo '[[ ]]'"));
    }
    if t.ends_with(" then") || t.ends_with("; then") || t.ends_with("; do") {
        errors.push(format!("linha {n}: 'then'/'do' no fim da linha (bash)"));
    }
    if line.contains(" ? ") && line.contains(" : ") {
        errors.push(format!("linha {n}: operador ternario (so no PowerShell 7)"));
    }
    if t.ends_with(" &") {
        errors.push(format!("linha {n}: '&' no fim da linha (segundo plano e bash / PowerShell 7)"));
    }
    for d in 1..=9 {
        if line.contains(&format!("${d}")) && !line.contains(&format!("${d}.")) {
            errors.push(format!("linha {n}: parametro posicional de bash ${d}"));
        }
    }
}

/// Comandos nativos no inicio de um comando precisam ser seguidos de uma checagem de $LASTEXITCODE
/// (ou estar dentro de um bloco de Invoke-Step / Invoke-Run / Invoke-Logged, que a faz).
fn lint_native(code: &str, errors: &mut Vec<String>) {
    let lines: Vec<&str> = code.lines().collect();
    let mut frames: Vec<bool> = Vec::new();
    for (idx, raw) in lines.iter().enumerate() {
        let logged_line = LOGGED_KEYWORDS.iter().any(|k| raw.contains(k));
        let in_logged = logged_line || frames.iter().any(|f| *f);
        let t = raw.trim().trim_start_matches('&').trim();
        let first = t.split_whitespace().next().unwrap_or("");
        if NATIVE_COMMANDS.contains(&first) && !in_logged {
            let window = lines[idx..lines.len().min(idx + 3)].join(" ");
            if !window.contains("LASTEXITCODE") && !window.contains("Assert-Native") {
                errors.push(format!("linha {}: '{first}' sem checar $LASTEXITCODE nas 2 linhas seguintes", idx + 1));
            }
        }
        for c in raw.chars() {
            match c {
                '{' => frames.push(logged_line),
                '}' => {
                    frames.pop();
                }
                _ => {}
            }
        }
    }
}

fn function_names(src: &str) -> Vec<String> {
    src.lines()
        .filter_map(|l| l.trim_start().strip_prefix("function "))
        .filter_map(|rest| rest.split(|c: char| c == ' ' || c == '(' || c == '{').next())
        .map(str::to_string)
        .collect()
}

/// `Verbo-Nome` do codigo (fora de strings): precisa ser cmdlet conhecido ou funcao definida.
fn lint_cmdlets(code: &str, defined: &[String], errors: &mut Vec<String>) {
    for (n, line) in code.lines().enumerate() {
        let mut word = String::new();
        let mut prev = ' ';
        for c in line.chars().chain(std::iter::once(' ')) {
            if c.is_ascii_alphanumeric() || c == '-' {
                word.push(c);
            } else {
                if prev != '-' && is_verb_noun(&word) && !KNOWN_CMDLETS.contains(&word.as_str()) && !defined.contains(&word) {
                    errors.push(format!("linha {}: '{word}' nao e um cmdlet conhecido nem funcao definida (erro de digitacao?)", n + 1));
                }
                word.clear();
            }
            prev = c;
        }
    }
}

fn is_verb_noun(w: &str) -> bool {
    let Some((verb, noun)) = w.split_once('-') else { return false };
    let mut v = verb.chars();
    v.next().is_some_and(|c| c.is_ascii_uppercase())
        && v.all(|c| c.is_ascii_lowercase())
        && noun.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && noun.chars().all(|c| c.is_ascii_alphanumeric())
}

const LIB_FUNCTIONS_HINT: &str = "lib.ps1";

fn lint_ps(name: &str, src: &str, gate: bool, lib_functions: &[String], r: &mut Report) {
    let mut errors: Vec<String> = Vec::new();
    for (n, line) in src.lines().enumerate() {
        if !line.is_ascii() {
            errors.push(format!("linha {}: caractere nao ASCII (o PowerShell 5.1 le o arquivo como ANSI)", n + 1));
        }
    }
    let lexed = lex(src);
    errors.extend(lexed.errors.iter().cloned());
    for (n, line) in lexed.code.lines().enumerate() {
        lint_line(n + 1, line, &mut errors);
    }
    lint_native(&lexed.code, &mut errors);
    if gate {
        if !src.contains("$ErrorActionPreference = 'Stop'") {
            errors.push("falta `$ErrorActionPreference = 'Stop'`".into());
        }
        let last = lexed.code.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
        if !last.starts_with("exit") {
            errors.push(format!("o script deve terminar com `exit N` explicito (ultima linha de codigo: '{last}')"));
        }
        let mut defined = function_names(src);
        defined.extend(lib_functions.iter().cloned());
        let uses_lib = lib_functions.iter().any(|f| lexed.code.contains(f.as_str()));
        if uses_lib && !src.contains(&format!("\\{LIB_FUNCTIONS_HINT}")) {
            errors.push("usa funcoes de lib.ps1 sem carrega-lo (`. \"$PSScriptRoot\\lib.ps1\"`)".into());
        }
        lint_cmdlets(&lexed.code, &defined, &mut errors);
    }
    r.checks += 1;
    for e in errors {
        r.errors.push(format!("{name}: {e}"));
    }
}

fn check_lint_all(root: &Path, r: &mut Report) {
    let lib = read(root, "scripts/lib.ps1", r);
    let lib_functions = function_names(&lib);
    let mut files: Vec<String> = list_ext(root, "scripts", ".ps1").into_iter().map(|n| format!("scripts/{n}")).collect();
    files.push("verify.ps1".to_string());
    for f in files {
        let src = read(root, &f, r);
        let stem = f.rsplit('/').next().unwrap_or("").trim_end_matches(".ps1").to_string();
        let gate = f.starts_with("scripts/") && (GATE_PS1.contains(&stem.as_str()) || stem == "bench-latency");
        lint_ps(&f, &src, gate, &lib_functions, r);
    }
}

// ---------------------------------------------------------------------------------------------
// auto-teste do lint: cada trecho ruim precisa ser pego e cada bom precisa passar

fn lint_errors(src: &str) -> Vec<String> {
    let mut r = Report { errors: Vec::new(), checks: 0 };
    lint_ps("t.ps1", src, true, &[], &mut r);
    r.errors
}

fn self_test() -> bool {
    let good = "$ErrorActionPreference = 'Stop'\n# comentario com ( { aspas \"\nif ($a -eq 'x(') { Write-Host \"v=$($b -join ' ')\" }\n$h = @{ a = 1 }\n$s = @'\nlinha ) solta\n'@\nexit 0\n";
    let bad: &[(&str, &str)] = &[
        ("chave sem fechar", "$ErrorActionPreference = 'Stop'\nif ($a) {\nexit 0\n"),
        ("parenteses sobrando", "$ErrorActionPreference = 'Stop'\n$a = (1))\nexit 0\n"),
        ("aspas sem fechar", "$ErrorActionPreference = 'Stop'\n$a = 'abc\nexit 0\n"),
        ("aspas duplas sem fechar", "$ErrorActionPreference = 'Stop'\nWrite-Host \"abc\nexit 0\n"),
        ("&&", "$ErrorActionPreference = 'Stop'\ncargo build && cargo test\nexit 0\n"),
        ("??", "$ErrorActionPreference = 'Stop'\n$a = $b ?? 1\nexit 0\n"),
        ("ternario", "$ErrorActionPreference = 'Stop'\n$a = $b ? 1 : 2\nexit 0\n"),
        ("fi", "$ErrorActionPreference = 'Stop'\nfi\nexit 0\n"),
        ("sem exit", "$ErrorActionPreference = 'Stop'\nWrite-Host 'x'\n"),
        ("sem Stop", "Write-Host 'x'\nexit 0\n"),
        ("nao ASCII", "$ErrorActionPreference = 'Stop'\n# a\u{e7}\u{e3}o\nexit 0\n"),
        ("nativo sem LASTEXITCODE", "$ErrorActionPreference = 'Stop'\ncargo build\nWrite-Host 'x'\nWrite-Host 'y'\nWrite-Host 'z'\nexit 0\n"),
        ("cmdlet desconhecido", "$ErrorActionPreference = 'Stop'\nGet-Contnet x\nexit 0\n"),
        ("here-string aberta", "$ErrorActionPreference = 'Stop'\n$s = @'\nabc\nexit 0\n"),
    ];
    let mut ok = true;
    let e = lint_errors(good);
    if !e.is_empty() {
        eprintln!("self-test: trecho bom rejeitado: {e:?}");
        ok = false;
    }
    let native_ok = "$ErrorActionPreference = 'Stop'\ncargo build\nif ($LASTEXITCODE -ne 0) { exit 1 }\nfunction Invoke-Step { }\nInvoke-Step 'x' { cargo test }\nexit 0\n";
    let mut r = Report { errors: Vec::new(), checks: 0 };
    lint_ps("t.ps1", native_ok, true, &[], &mut r);
    if !r.errors.is_empty() {
        eprintln!("self-test: trecho nativo bom rejeitado: {:?}", r.errors);
        ok = false;
    }
    for (what, src) in bad {
        if lint_errors(src).is_empty() {
            eprintln!("self-test: nao pegou: {what}");
            ok = false;
        }
    }
    if ok {
        println!("check-ps1-parity: auto-teste ok ({} casos ruins pegos)", bad.len());
    }
    ok
}
