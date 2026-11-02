//! The table of commands (kept sorted: `--list` prints it in this order).

use crate::args::Glob;
use crate::cmds::*;
use crate::ctx::Ctx;
use crate::opts::Opt;

pub struct Applet {
    pub name: &'static str,
    pub run: fn(&mut Ctx, Vec<String>) -> i32,
    pub glob: Glob,
    /// Option table, only needed by `Glob::SkipFirstOperand`.
    pub spec: &'static [Opt],
}

const fn a(name: &'static str, run: fn(&mut Ctx, Vec<String>) -> i32) -> Applet {
    Applet {
        name,
        run,
        glob: Glob::All,
        spec: &[],
    }
}

const fn g(name: &'static str, run: fn(&mut Ctx, Vec<String>) -> i32, glob: Glob) -> Applet {
    Applet {
        name,
        run,
        glob,
        spec: &[],
    }
}

pub static APPLETS: &[Applet] = &[
    a("basename", misc::basename),
    a("cat", cat::run),
    a("clear", misc::clear),
    a("cp", fileops::cp),
    a("cut", textutils::cut),
    a("date", date::run),
    a("df", du::df),
    a("diff", diff::run),
    a("dirname", misc::dirname),
    a("du", du::du),
    a("echo", misc::echo),
    g("env", misc::env, Glob::No),
    a("false", misc::false_),
    g("find", find::run, Glob::Find),
    Applet {
        name: "grep",
        run: grep::run,
        glob: Glob::SkipFirstOperand(&['e', 'f']),
        spec: grep::SPEC,
    },
    a("head", headtail::head),
    a("less", less::run),
    a("ln", links::run),
    a("ls", ls::run),
    a("mkdir", fileops::mkdir),
    a("mv", fileops::mv),
    a("nl", textutils::nl),
    a("pwd", misc::pwd),
    a("realpath", misc::realpath),
    a("rev", textutils::rev),
    a("rm", fileops::rm),
    Applet {
        name: "sed",
        run: sed::run,
        glob: Glob::SkipFirstOperand(&['e', 'f']),
        spec: sed::SPEC,
    },
    a("seq", misc::seq),
    a("sleep", misc::sleep),
    a("sort", sort::run),
    a("stat", stat::run),
    a("tail", headtail::tail),
    a("tee", textutils::tee),
    a("touch", fileops::touch),
    g("tr", textutils::tr, Glob::No),
    a("tree", tree::run),
    a("true", misc::true_),
    a("uniq", textutils::uniq),
    a("wc", wc::run),
    a("which", misc::which),
    g("xargs", xargs::run, Glob::No),
    a("yes", misc::yes),
];

/// Looks an applet up by name (exact, lower case).
pub fn find(name: &str) -> Option<&'static Applet> {
    APPLETS.iter().find(|a| a.name == name)
}

#[cfg(test)]
mod tests {
    #[test]
    fn table_is_sorted_and_unique() {
        let names: Vec<&str> = super::APPLETS.iter().map(|a| a.name).collect();
        let mut sorted = names.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(names, sorted);
    }
}
