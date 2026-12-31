//! Names the translator by what it is made of (`TRANSLATOR`): what earlier runs kept of its work holds as long as that is the same, and nobody has to
//! remember to count a version up.
//!
//! Its code alone counts, without comments and blank lines (until 2026-12-31 these did too, and a word mended in one had every player prepare their shaders again). And where a change of the code was shown to make the
//! very same of every program play can use, `same.txt` says so: such a translator goes by the name of the one before it.

use std::path::{Path, PathBuf};

fn files(d: &Path, l: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, l);
        } else if p.extension().is_some_and(|x| x == "rs") {
            l.push(p);
        }
    }
}
/// A program's text without its comments, each line without what stands blank around it, and without empty ones.
fn bare(t: &str) -> String {
    let c: Vec<char> = t.chars().filter(|c| *c != '\r').collect();
    let at = |i: usize| c.get(i).copied().unwrap_or('\0');
    let (mut out, mut i) = (String::new(), 0);
    while i < c.len() {
        match c[i] {
            '/' if at(i + 1) == '/' => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
            }
            '/' if at(i + 1) == '*' => {
                let mut deep = 0;
                loop {
                    match (at(i), at(i + 1)) {
                        ('/', '*') => (deep, i) = (deep + 1, i + 2),
                        ('*', '/') => (deep, i) = (deep - 1, i + 2),
                        _ => i += 1,
                    }
                    if deep == 0 || i >= c.len() {
                        break;
                    }
                }
            }
            // (A text, whatever stands in it. One with signs before it that make it a raw one ends at as many.)
            '"' => {
                let signs = out.chars().rev().take_while(|x| *x == '#').count();
                let raw = out.trim_end_matches('#').ends_with('r');
                out.push('"');
                i += 1;
                while i < c.len() {
                    out.push(c[i]);
                    if c[i] == '\\' && !raw {
                        out.push(at(i + 1));
                        i += 1;
                    } else if c[i] == '"' && (!raw || (1..=signs).all(|k| at(i + k) == '#')) {
                        break;
                    }
                    i += 1;
                }
                i += 1;
            }
            // (One letter, or how long something lives.)
            '\'' if at(i + 1) == '\\' || at(i + 2) == '\'' => {
                let end = (i + 2..c.len()).find(|k| c[*k] == '\'' && (at(i + 1) != '\\' || *k > i + 2)).unwrap_or(c.len() - 1);
                out.extend(&c[i..=end]);
                i = end + 1;
            }
            x => {
                out.push(x);
                i += 1;
            }
        }
    }
    out.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}
fn main() {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut add = |b: &[u8]| b.iter().for_each(|b| h = (h ^ *b as u64).wrapping_mul(0x100_0000_01b3));
    for d in ["src", "../gcn/src"] {
        println!("cargo:rerun-if-changed={d}");
        let mut l = Vec::new();
        files(Path::new(d), &mut l);
        l.sort();
        for f in l {
            add(f.file_name().unwrap().to_string_lossy().as_bytes());
            add(bare(&std::fs::read_to_string(&f).unwrap()).as_bytes());
        }
    }
    // (The library that writes the words down.)
    println!("cargo:rerun-if-changed=../../Cargo.lock");
    let lock = std::fs::read_to_string("../../Cargo.lock").unwrap_or_default().replace('\r', "");
    for p in ["rspirv", "spirv"] {
        add(lock.split("[[package]]").find(|x| x.contains(&format!("name = \"{p}\"\n"))).unwrap_or("").as_bytes());
    }
    println!("cargo:rerun-if-changed=same.txt");
    let (own, same) = (format!("{h:016x}"), std::fs::read_to_string("same.txt").unwrap_or_default());
    let name = same.lines().filter_map(|l| l.split_once(' ')).find(|l| l.0 == own).map_or(own.as_str(), |l| l.1.split(' ').next().unwrap_or_default());
    println!("cargo:rustc-env=TRANSLATOR={name}");
    println!("cargo:rustc-env=TRANSLATOR_CODE={own}");
}
