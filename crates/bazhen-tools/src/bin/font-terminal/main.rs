//! `scripts/xtask.sh font-terminal`: regenerates the web terminal's bundled font, the Mono faces
//! of Nerd Fonts' `JetBrainsMono`, from one pinned release. Never run by `make check` or CI: it
//! downloads the release, and does every font operation with fontTools through `uvx`, so it needs
//! the network and uv. Its outputs are committed, and the web client's tests hold them to the
//! hashes it records.
//!
//! The icons are the same glyphs in every face, so they ship once: four text faces without the
//! private-use code points, and one symbols face with only them.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use bazhen_rails::{Env, remove_own_link, root_of};
use sha2::{Digest as _, Sha256};

const RELEASE: &str = "v3.5.1";
const ARCHIVE_URL: &str =
    "https://github.com/ryanoasis/nerd-fonts/releases/download/v3.5.1/JetBrainsMono.tar.xz";
const ARCHIVE_SHA256: &str = "04d5e8f903693f9dd13e16f867e994834e681eb3c72c0d337a770dcda09010cf";
const FONTTOOLS: &str = "fonttools[woff]==4.68.0";

/// The upstream Mono faces, and what each is cut into.
const TEXT_FACES: [&str; 4] = ["Regular", "Bold", "Italic", "BoldItalic"];
const SYMBOLS_SOURCE: &str = "Regular";
const SYMBOLS_FILE: &str = "JetBrainsMonoNFM-Symbols.woff2";

fn text_file(face: &str) -> String {
    format!("JetBrainsMonoNFM-{face}.woff2")
}

fn upstream(face: &str) -> String {
    format!("JetBrainsMonoNerdFontMono-{face}.ttf")
}

/// The Basic Multilingual Plane's private use area and plane 15, where Nerd Fonts puts its icons.
const PRIVATE_USE: [(u32, u32); 2] = [(0xe000, 0xf8ff), (0xf_0000, 0xf_fffd)];

fn is_private_use(cp: u32) -> bool {
    PRIVATE_USE.iter().any(|&(lo, hi)| (lo..=hi).contains(&cp))
}

/// Code points as sorted inclusive runs.
fn runs(code_points: &BTreeSet<u32>) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for &cp in code_points {
        match out.last_mut() {
            Some(last) if last.1.checked_add(1) == Some(cp) => last.1 = cp,
            _ => out.push((cp, cp)),
        }
    }
    out
}

/// Runs as pyftsubset's `--unicodes` takes them.
fn unicodes_arg(runs: &[(u32, u32)]) -> String {
    runs.iter()
        .map(|&(lo, hi)| {
            if lo == hi {
                format!("{lo:X}")
            } else {
                format!("{lo:X}-{hi:X}")
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// The value of `name="…"` in a tag's text.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let at = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    let rest = tag.get(at..)?;
    rest.get(..rest.find('"')?)
}

/// Every code point a font maps for Unicode, from `ttx -t cmap` output. A legacy Mac Roman
/// subtable maps byte codes, not code points, so only the Unicode and Windows Unicode subtables
/// count.
fn cmap_of(ttx: &str) -> BTreeSet<u32> {
    let mut out = BTreeSet::new();
    for table in ttx.split("<cmap_format_").skip(1) {
        let Some((tag, rest)) = table.split_once('>') else {
            continue;
        };
        let body = rest.split("</cmap_format_").next().unwrap_or_default();
        let platform = attribute(tag, "platformID");
        let encoding = attribute(tag, "platEncID");
        let unicode = platform == Some("0")
            || (platform == Some("3") && matches!(encoding, Some("1" | "10")));
        if !unicode {
            continue;
        }
        for map in body.split("<map code=\"0x").skip(1) {
            let hex = map.split('"').next().unwrap_or_default();
            if let Ok(cp) = u32::from_str_radix(hex, 16) {
                out.insert(cp);
            }
        }
    }
    out
}

/// The archive README's "Icon sets" section: each icon set's upstream and licence.
fn icon_sets(archive_readme: &str) -> Result<String, String> {
    let missing = || "the archive's README has no Icon sets section".to_owned();
    let (_, after) = archive_readme
        .split_once("\n## Icon sets\n")
        .ok_or_else(missing)?;
    let section = match after.find("\n## ") {
        Some(end) => after.get(..=end).unwrap_or(after),
        None => return Err(missing()),
    };
    Ok(section.trim().to_owned())
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut hex, byte| {
            // Writing to a String can't fail.
            write!(hex, "{byte:02x}").ok();
            hex
        })
}

/// The licence notice shipped beside the fonts.
fn notice(ofl: &str, icons: &str) -> String {
    [
        &format!("JetBrainsMono Nerd Font Mono, from Nerd Fonts {RELEASE}"),
        ARCHIVE_URL,
        &format!("sha256 {ARCHIVE_SHA256}"),
        "",
        "The web terminal's font is cut from this release's JetBrainsMonoNerdFontMono faces: four text",
        "faces without the private-use code points, and one face with only them. No glyph is changed.",
        "",
        "JetBrains Mono is licensed under the SIL Open Font License 1.1:",
        "",
        ofl.trim(),
        "",
        "The icons patched in by Nerd Fonts come from these sets, under these licences:",
        "",
        icons,
        "",
    ]
    .join("\n")
}

/// Every glyph's advance a cell font has, out of a 1000-unit em: a letter's, and so an icon's.
const CELL_ADVANCE: u64 = 600;

/// A font's em and each glyph's advance, from `ttx -t head -t hmtx` output.
fn metrics(ttx: &str) -> Result<(u64, Vec<u64>), String> {
    let em = ttx
        .split("<unitsPerEm ")
        .nth(1)
        .and_then(|tag| attribute(&format!(" {tag}"), "value").map(str::to_owned))
        .and_then(|value| value.parse().ok())
        .ok_or("the font's head has no unitsPerEm")?;
    let advances = ttx
        .split("<mtx ")
        .skip(1)
        .map(|tag| {
            attribute(&format!(" {tag}"), "width")
                .and_then(|width| width.parse().ok())
                .ok_or_else(|| {
                    format!(
                        "an hmtx entry without a width: <mtx {}",
                        tag.lines().next().unwrap_or_default()
                    )
                })
        })
        .collect::<Result<Vec<u64>, String>>()?;
    Ok((em, advances))
}

/// The advances that aren't one cell's, each once, in the order they first appear.
fn off_cell(em: u64, advances: &[u64]) -> Vec<u64> {
    let mut off = Vec::new();
    for &advance in advances {
        if advance * 1000 != CELL_ADVANCE * em && !off.contains(&advance) {
            off.push(advance);
        }
    }
    off
}

/// A file the README records.
#[derive(Debug)]
struct Recorded {
    name: String,
    bytes: usize,
    sha256: String,
}

/// The font directory's README: where the files came from, and the hashes the tests hold them to.
fn readme(files: &[Recorded]) -> String {
    let rows: Vec<String> = files
        .iter()
        .map(|f| format!("- `{}`: {} bytes, sha256 `{}`", f.name, f.bytes, f.sha256))
        .collect();
    format!(
        "# The terminal's font

JetBrainsMono Nerd Font Mono, cut from the Nerd Fonts {RELEASE} release, JetBrains Mono 2.304
patched with Nerd Fonts' icons. Generated by `make font-terminal`
(`crates/bazhen-tools/src/bin/font-terminal/main.rs`); don't edit these files by hand.

- Archive: {ARCHIVE_URL}
- Archive sha256: `{ARCHIVE_SHA256}`, as GitHub lists it for the release asset
- Cut with `{FONTTOOLS}` (`uvx --from '{FONTTOOLS}' fonttools subset`)

The Mono faces give every glyph, icons included, the same 600/1000 advance, so an icon fills one
cell. The icons are the same glyphs in every face, so they ship once:

- `JetBrainsMonoNFM-<face>.woff2`: each upstream Mono face with its private-use code points
  (U+E000–F8FF and plane 15) removed.
- `{SYMBOLS_FILE}`: the {SYMBOLS_SOURCE} face's private-use code points only.

Together they hold every code point of the upstream faces; the script checks that before it
writes them. `symbols-ranges.json` lists the symbols face's code points, as inclusive runs.

## Licence

The licence notice ships with the page, at `apps/web/public/fonts/LICENSE.txt`: JetBrains Mono's
OFL 1.1 and the icon sets' licences, from the archive's `OFL.txt` and `README.md`.

The OFL keeps a Reserved Font Name from a modified version, and these faces are cut from the
originals. JetBrains Mono declares none: the copyright line of the archive's `OFL.txt`, which is
where the OFL puts one (\"Copyright … with Reserved Font Name …\"), is only
\"Copyright 2020 The JetBrains Mono Project Authors\". Upstream's own
[OFL.txt](https://github.com/JetBrains/JetBrainsMono/blob/master/OFL.txt) reads the same. Of the
icon sets, Pomicons reserves the name Pomicons (its own LICENSE: \"with Reserved Font Name
Pomicons\"), which none of these faces is called.

## Files

{}
",
        rows.join("\n")
    )
}

/// The symbols face's code points as `symbols-ranges.json` lists them.
fn ranges_json(runs: &[(u32, u32)]) -> String {
    let rows: Vec<String> = runs
        .iter()
        .map(|(lo, hi)| format!("  [{lo}, {hi}]"))
        .collect();
    format!("[\n{}\n]\n", rows.join(",\n"))
}

/// What `program` prints, run with `args`; its stderr goes to ours.
fn output(program: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(format!("{program} {}: {}", args.join(" "), out.status))
    }
}

/// fontTools, through uv, with `args`.
fn fonttools(args: &[&str]) -> Result<Vec<u8>, String> {
    let all = [&["--quiet", "--from", FONTTOOLS, "fonttools"][..], args].concat();
    output("uvx", &all)
}

fn shown(path: &Path) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| format!("{} isn't UTF-8", path.display()))
}

fn cmap_of_file(path: &Path) -> Result<BTreeSet<u32>, String> {
    let ttx = fonttools(&["ttx", "-q", "-t", "cmap", "-o", "-", shown(path)?])?;
    Ok(cmap_of(&String::from_utf8_lossy(&ttx)))
}

fn subset(source: &Path, out: &Path, unicodes: &str) -> Result<(), String> {
    fonttools(&[
        "subset",
        shown(source)?,
        &format!("--unicodes={unicodes}"),
        "--flavor=woff2",
        "--layout-features=*",
        "--name-IDs=*",
        "--notdef-outline",
        &format!("--output-file={}", shown(out)?),
    ])
    .map(drop)
}

/// The advances in a cut face that aren't one cell's, read by fontTools.
fn off_cell_file(path: &Path) -> Result<Vec<u64>, String> {
    let ttx = fonttools(&[
        "ttx",
        "-q",
        "-t",
        "head",
        "-t",
        "hmtx",
        "-o",
        "-",
        shown(path)?,
    ])?;
    let (em, advances) = metrics(&String::from_utf8_lossy(&ttx))?;
    Ok(off_cell(em, &advances))
}

/// Downloads the archive with Python's standard library, in fontTools' own environment.
fn download(to: &Path) -> Result<(), String> {
    let fetch = "import sys, urllib.request; urllib.request.urlretrieve(sys.argv[1], sys.argv[2])";
    let args = [
        "--quiet",
        "--from",
        FONTTOOLS,
        "python",
        "-I",
        "-c",
        fetch,
        ARCHIVE_URL,
        shown(to)?,
    ];
    output("uvx", &args).map(drop)
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn cut(root: &Path, work: &Path) -> Result<Vec<Recorded>, String> {
    let font_dir = root.join("apps/web/src/terminal/font");
    let tarball = work.join("JetBrainsMono.tar.xz");
    download(&tarball)?;
    let got = sha256(&read(&tarball)?);
    if got != ARCHIVE_SHA256 {
        return Err(format!("archive sha256 is {got}, not {ARCHIVE_SHA256}"));
    }
    output("tar", &["-xJf", shown(&tarball)?, "-C", shown(work)?])?;

    let symbols_source = cmap_of_file(&work.join(upstream(SYMBOLS_SOURCE)))?;
    let symbols: BTreeSet<u32> = symbols_source
        .iter()
        .copied()
        .filter(|&cp| is_private_use(cp))
        .collect();
    let mut outputs = Vec::new();
    for face in TEXT_FACES {
        let source = work.join(upstream(face));
        let all = cmap_of_file(&source)?;
        let (icons, text): (BTreeSet<u32>, BTreeSet<u32>) =
            all.iter().partition(|&&cp| is_private_use(cp));
        if icons != symbols {
            return Err(format!("{face} has other icons than {SYMBOLS_SOURCE}"));
        }
        let out = font_dir.join(text_file(face));
        subset(&source, &out, &unicodes_arg(&runs(&text)))?;
        let kept: BTreeSet<u32> = cmap_of_file(&out)?.union(&symbols).copied().collect();
        let lost: BTreeSet<u32> = all.difference(&kept).copied().collect();
        if !lost.is_empty() {
            return Err(format!("{face} lost {}", unicodes_arg(&runs(&lost))));
        }
        outputs.push(out);
    }
    let symbols_out = font_dir.join(SYMBOLS_FILE);
    subset(
        &work.join(upstream(SYMBOLS_SOURCE)),
        &symbols_out,
        &unicodes_arg(&PRIVATE_USE),
    )?;
    if cmap_of_file(&symbols_out)? != symbols {
        return Err(format!(
            "{SYMBOLS_FILE} doesn't hold exactly {SYMBOLS_SOURCE}'s icons"
        ));
    }
    outputs.push(symbols_out);
    for out in &outputs {
        let off = off_cell_file(out)?;
        if !off.is_empty() {
            let widths: Vec<String> = off.iter().map(u64::to_string).collect();
            return Err(format!(
                "{} has glyphs {} wide, not one cell",
                out.display(),
                widths.join(", ")
            ));
        }
    }

    write(
        &font_dir.join("symbols-ranges.json"),
        &ranges_json(&runs(&symbols)),
    )?;
    let text_of =
        |name: &str| read(&work.join(name)).map(|b| String::from_utf8_lossy(&b).into_owned());
    write(
        &root.join("apps/web/public/fonts/LICENSE.txt"),
        &notice(&text_of("OFL.txt")?, &icon_sets(&text_of("README.md")?)?),
    )?;
    let files = outputs
        .iter()
        .map(|path| {
            let bytes = read(path)?;
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_owned();
            Ok(Recorded {
                name,
                bytes: bytes.len(),
                sha256: sha256(&bytes),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    write(&font_dir.join("README.md"), &readme(&files))?;
    Ok(files)
}

fn main() -> ExitCode {
    let env: Env = std::env::vars_os().collect();
    let mut stderr = io::stderr().lock();
    let Some(root) = root_of(&env) else {
        // Nowhere left to report a write to stderr that failed.
        writeln!(stderr, "font-terminal: run it as make font-terminal.").ok();
        return ExitCode::from(2);
    };
    remove_own_link(&env, &root);
    let work: PathBuf = std::env::temp_dir().join(format!("terminal-font-{}", std::process::id()));
    if let Err(e) = fs::create_dir(&work) {
        writeln!(stderr, "font-terminal: {}: {e}", work.display()).ok();
        return ExitCode::FAILURE;
    }
    let made = cut(&root, &work);
    if let Err(e) = fs::remove_dir_all(&work) {
        writeln!(stderr, "font-terminal: {}: {e}", work.display()).ok();
    }
    match made {
        Ok(files) => {
            let mut stdout = io::stdout().lock();
            for f in files {
                writeln!(stdout, "font-terminal: {} {} bytes", f.name, f.bytes).ok();
            }
            ExitCode::SUCCESS
        }
        Err(why) => {
            writeln!(stderr, "font-terminal: {why}").ok();
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_private_use_area_and_plane_15_as_icons_and_nothing_around_them() {
        let edges = [
            0xdfff, 0xe000, 0xf8ff, 0xf900, 0xe_ffff, 0xf_0000, 0xf_fffd, 0xf_fffe,
        ];
        assert_eq!(
            edges.map(is_private_use),
            [false, true, true, false, false, true, true, false]
        );
    }

    #[test]
    fn writes_code_points_as_the_runs_pyftsubset_takes_whatever_their_order() {
        let cps: BTreeSet<u32> = [0x42, 0x41, 0x43, 0xe0b0, 0x41, 0xf_0001].into();
        assert_eq!(unicodes_arg(&runs(&cps)), "41-43,E0B0,F0001");
    }

    #[test]
    fn reads_a_font_s_unicode_subtables_and_not_a_mac_roman_one_s_byte_codes() {
        let ttx = r#"<cmap>
    <cmap_format_4 platformID="0" platEncID="3" language="0">
      <map code="0x41" name="A"/>
    </cmap_format_4>
    <cmap_format_6 platformID="1" platEncID="0" language="0">
      <map code="0x0" name="NULL"/>
      <map code="0x80" name="Adieresis"/>
    </cmap_format_6>
    <cmap_format_12 platformID="3" platEncID="10" format="12" reserved="0" length="1" language="0" nGroups="1">
      <map code="0xf0001" name="md_ab"/>
    </cmap_format_12>
    <cmap_format_4 platformID="3" platEncID="1" language="0">
      <map code="0xe0b0" name="pl_left_hard_divider"/>
    </cmap_format_4>
  </cmap>"#;
        assert_eq!(cmap_of(ttx), [0x41, 0xe0b0, 0xf_0001].into());
    }

    #[test]
    fn takes_the_icon_sets_licence_table_from_the_archive_s_readme() {
        let text =
            "# Nerd Fonts\n\n## Icon sets\n\n| set | licence |\n| a | MIT |\n\n## Which font?\n";
        assert_eq!(
            (icon_sets(text), icon_sets("# Nerd Fonts\n")),
            (
                Ok("| set | licence |\n| a | MIT |".to_owned()),
                Err("the archive's README has no Icon sets section".to_owned())
            )
        );
    }

    #[test]
    fn reads_the_em_and_every_advance_and_finds_each_width_off_one_cell_once() {
        let ttx = r#"<ttFont>
  <head>
    <unitsPerEm value="2000"/>
  </head>
  <hmtx>
    <mtx name=".notdef" width="1200" lsb="90"/>
    <mtx name="A" width="1200" lsb="50"/>
    <mtx name="wide" width="2400" lsb="0"/>
    <mtx name="zero" width="0" lsb="0"/>
    <mtx name="wider" width="2400" lsb="0"/>
  </hmtx>
</ttFont>"#;
        let (em, advances) = metrics(ttx).unwrap();
        assert_eq!(
            (em, advances.len(), off_cell(em, &advances)),
            (2000, 5, vec![2400, 0])
        );
    }

    #[test]
    fn refuses_metrics_without_an_em_or_with_an_advance_it_cannot_read() {
        assert_eq!(
            [
                metrics(r#"<hmtx><mtx name="A" width="600" lsb="0"/></hmtx>"#).err(),
                metrics(r#"<unitsPerEm value="1000"/><mtx name="A" lsb="0"/>"#).err(),
            ],
            [
                Some("the font's head has no unitsPerEm".to_owned()),
                Some(r#"an hmtx entry without a width: <mtx name="A" lsb="0"/>"#.to_owned()),
            ]
        );
    }

    #[test]
    fn lists_each_file_in_its_readme_as_the_web_check_reads_it() {
        let files = [Recorded {
            name: "JetBrainsMonoNFM-Regular.woff2".to_owned(),
            bytes: 81_800,
            sha256: "a".repeat(64),
        }];
        let text = readme(&files);
        assert!(
            text.ends_with(&format!(
                "## Files\n\n- `JetBrainsMonoNFM-Regular.woff2`: 81800 bytes, sha256 `{}`\n",
                "a".repeat(64)
            )),
            "{text}"
        );
    }

    #[test]
    fn writes_the_symbols_ranges_as_json_runs() {
        assert_eq!(
            ranges_json(&[(57344, 57345), (983_041, 983_041)]),
            "[\n  [57344, 57345],\n  [983041, 983041]\n]\n"
        );
    }

    #[test]
    fn hashes_as_sha256_hex() {
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
