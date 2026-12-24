mod gui;

use std::path::{Path, PathBuf};
use std::process;

use azaro_polish::NEWS;
use azaro_polish::check::{CheckReport, check_text};
use azaro_polish::evolve::{self, EvolveConfig};
use azaro_polish::io::{read_any, resolve_output_path};
use azaro_polish::llm::{Backend, Style};
use azaro_polish::polish::{AiOpts, polish_file};

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help,
    Version,
    Check { input: PathBuf },
    Evolve { input: PathBuf, seed: u64, generations: usize },
    Polish { input: PathBuf, out: Option<PathBuf>, ai: Option<AiOpts> },
    Both { input: PathBuf, ai: Option<AiOpts> },
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        // Keep the console subsystem so terminal runs wait and preserve exit codes.
        // Only detach when double-clicked (this exe is the sole process in its console).
        #[cfg(windows)]
        detach_own_console();
        if let Err(err) = gui::run() {
            eprintln!("error: {err}");
            process::exit(1);
        }
        return;
    }
    match parse_args(&args).and_then(run) {
        Ok(msg) => {
            if !msg.is_empty() {
                println!("{msg}");
            }
        }
        Err(err) => {
            eprintln!("error: {err}");
            process::exit(1);
        }
    }
}

#[cfg(windows)]
fn detach_own_console() {
    unsafe {
        use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
        let mut pids = [0u32; 2];
        if GetConsoleProcessList(pids.as_mut_ptr(), 2) == 1 {
            let _ = FreeConsole();
        }
    }
}

fn parse_args(args: &[String]) -> Result<Command, String> {
    if args.is_empty() {
        return Ok(Command::Help);
    }
    match args[0].as_str() {
        "-h" | "--help" | "help" => Ok(Command::Help),
        "-V" | "--version" => Ok(Command::Version),
        "check" => {
            if args.len() != 2 {
                return Err("usage: Azaro Polish check <file>".to_owned());
            }
            Ok(Command::Check {
                input: PathBuf::from(&args[1]),
            })
        }
        "evolve" => parse_evolve_args(&args[1..]),
        "polish" | "rewrite" => parse_polish_args(&args[1..], false),
        arg if arg.starts_with('-') && !matches!(arg, "-o" | "--out" | "--ai" | "--model" | "--style") => {
            Err(format!("unknown flag '{arg}'; run --help for usage"))
        }
        _ => parse_polish_args(args, true),
    }
}

fn parse_polish_args(rest: &[String], both: bool) -> Result<Command, String> {
    let mut input: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let (mut backend, mut model, mut style) = (None, None, Style::General);
    let mut i = 0;

    while i < rest.len() {
        let flag = rest[i].as_str();
        let mut value = || {
            i += 1;
            rest.get(i).cloned().ok_or_else(|| format!("missing value after {flag}"))
        };
        match flag {
            "-o" | "--out" => out = Some(PathBuf::from(value()?)),
            "--ai" => {
                backend = Some(match value()?.as_str() {
                    "local" => Backend::Local,
                    "cloud" => Backend::Cloud,
                    other => return Err(format!("unknown --ai '{other}'; use local or cloud")),
                })
            }
            "--model" => model = Some(value()?),
            "--style" => style = Style::parse(&value()?)?,
            arg if arg.starts_with('-') => {
                return Err(format!("unknown flag '{arg}'; run --help for usage"));
            }
            path => {
                if input.is_some() {
                    return Err("multiple input files provided; pass one file at a time".to_owned());
                }
                input = Some(PathBuf::from(path));
            }
        }
        i += 1;
    }

    if backend.is_none() && (model.is_some() || style != Style::General) {
        return Err("--model and --style need --ai local or --ai cloud".to_owned());
    }
    let ai = backend.map(|backend| AiOpts { backend, model, style });
    let input = input.ok_or_else(|| "usage: Azaro Polish polish <file> [--out <output>] [--ai local|cloud]".to_owned())?;
    if both {
        if out.is_some() {
            return Err("--out belongs to the polish command: Azaro Polish polish <file> --out <output>".to_owned());
        }
        return Ok(Command::Both { input, ai });
    }
    Ok(Command::Polish { input, out, ai })
}

fn parse_evolve_args(rest: &[String]) -> Result<Command, String> {
    let defaults = EvolveConfig::default();
    let mut input: Option<PathBuf> = None;
    let mut seed = defaults.seed;
    let mut generations = defaults.generations;
    let mut i = 0;

    while i < rest.len() {
        let flag = rest[i].as_str();
        let mut value = || {
            i += 1;
            rest.get(i).cloned().ok_or_else(|| format!("missing value after {flag}"))
        };
        match flag {
            "--seed" => {
                let raw = value()?;
                seed = raw
                    .parse::<u64>()
                    .map_err(|_| format!("invalid --seed '{raw}'; expected a non-negative integer"))?;
            }
            "--generations" => {
                let raw = value()?;
                generations = raw
                    .parse::<usize>()
                    .map_err(|_| format!("invalid --generations '{raw}'; expected a positive integer"))?;
                if generations == 0 {
                    return Err("--generations must be at least 1".to_owned());
                }
            }
            arg if arg.starts_with('-') => {
                return Err(format!("unknown flag '{arg}'; run --help for usage"));
            }
            path => {
                if input.is_some() {
                    return Err("multiple eval files provided; pass one file at a time".to_owned());
                }
                input = Some(PathBuf::from(path));
            }
        }
        i += 1;
    }

    let input = input.ok_or_else(|| "usage: Azaro Polish evolve <eval-file> [--seed N] [--generations N]".to_owned())?;
    Ok(Command::Evolve {
        input,
        seed,
        generations,
    })
}

fn run(cmd: Command) -> Result<String, String> {
    match cmd {
        Command::Help => Ok(help_text()),
        Command::Version => Ok(format!("Azaro Polish {}\nWhat's new: {NEWS}", env!("CARGO_PKG_VERSION"))),
        Command::Check { input } => {
            let text = read_any(&input)?;
            let report = check_text(&text);
            Ok(format_check_report(&input, &report))
        }
        Command::Evolve {
            input,
            seed,
            generations,
        } => {
            let samples = evolve::load_eval_file(&input)?;
            let result = evolve::evolve(
                &samples,
                EvolveConfig {
                    seed,
                    generations,
                    ..EvolveConfig::default()
                },
            )?;
            Ok(evolve::format_result(&result))
        }
        Command::Polish { input, out, ai } => {
            let out_path = resolve_output_path(&input, out.as_deref())?;
            let done = polish_file(&input, &out_path, ai)?;
            Ok(format!(
                "Polished {} -> {}\nChanges applied: {}{}",
                input.display(),
                out_path.display(),
                done.changes,
                done.note
            ))
        }
        Command::Both { input, ai } => {
            let before = check_text(&read_any(&input)?);
            let out_path = resolve_output_path(&input, None)?;
            let done = polish_file(&input, &out_path, ai)?;
            let after = check_text(&done.text);
            Ok(format!(
                "Polished {} -> {}\nChanges applied: {}{}\nBefore: {}/100 ({})\nAfter:  {}/100 ({})\n{}",
                input.display(),
                out_path.display(),
                done.changes,
                done.note,
                before.score,
                before.verdict,
                after.score,
                after.verdict,
                after.disclaimer
            ))
        }
    }
}

fn format_check_report(path: &Path, r: &CheckReport) -> String {
    let confidence = if r.low_confidence {
        " (low confidence, under 25 words)"
    } else {
        ""
    };
    let mut out = format!(
        "File: {}\nAI-likeness score: {}/100 ({}){}\nWords: {}, Sentences: {}, Avg words/sentence: {:.1}, Length variance (CV): {:.2}\nAI phrases: {} ({:.1}/100w), AI-vocab words: {} ({:.1}/100w, weight sum {:.1})\nContractions: {}, Uncontracted pairs: {}, Formal transitions: {:.1}/100w\nRepeated 3-grams: {:.1}%, Repeated openers: {:.1}%",
        path.display(),
        r.score,
        r.verdict,
        confidence,
        r.word_count,
        r.signals.sentence_count,
        r.signals.avg_sentence_words,
        r.signals.sentence_len_cv,
        r.signals.cliche_hits,
        r.signals.cliche_per_100,
        r.signals.vocab_hits,
        r.signals.vocab_per_100,
        r.signals.vocab_weight_sum,
        r.signals.contraction_count,
        r.signals.uncontracted_count,
        r.signals.formal_transition_per_100,
        r.signals.repeated_trigram_ratio * 100.0,
        r.signals.repeated_opener_ratio * 100.0,
    );
    if r.flagged_sentences.is_empty() {
        out.push_str("\nFlagged sentences: 0");
    } else {
        out.push_str(&format!("\nFlagged sentences ({}):", r.flagged_sentences.len()));
        for flag in &r.flagged_sentences {
            out.push_str(&format!(
                "\n  [{}] {}\n      Reason: {}",
                flag.index,
                flag.text,
                flag.reasons.join("; ")
            ));
        }
    }
    out.push('\n');
    out.push_str(r.disclaimer);
    out
}

fn help_text() -> String {
    format!(
        "Azaro Polish {} - offline text polisher and AI-pattern checker
What's new: {NEWS}

Usage:
  Azaro Polish                          Open the desktop window
  Azaro Polish <file>                   Check, polish, and write name.polished.ext
  Azaro Polish polish <file> [-o path]  Polish without overwriting the input
  Azaro Polish check <file>             Score AI-like patterns offline (estimate only)
  Azaro Polish evolve <eval-file>       Tune candidate weights offline (prints only)
    [--seed N] [--generations N]        (JSONL or label\\ttext TSV; does not edit defaults)
  Add --ai local   for a deeper rewrite with a model on this PC (Ollama)
  Add --ai cloud   for the strongest rewrite with Claude (text leaves this PC)
  Also: --model <name>  --style general|academic|blog|formal|friendly
  Azaro Polish --version                Show version and what's new
  Azaro Polish --help                   Show this help

Supports .txt, .md, .docx and .pdf files up to 50 MB.
A .docx keeps its styles. A .pdf is read as text and written as name.polished.docx.",
        env!("CARGO_PKG_VERSION")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_file(name: &str, contents: &[u8]) -> (PathBuf, PathBuf) {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("azaro_polish_cli_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join(name);
        fs::write(&file, contents).unwrap();
        (dir, file)
    }

    #[test]
    fn parses_subcommands_and_bare_file() {
        assert_eq!(parse_args(&[]).unwrap(), Command::Help);
        assert_eq!(
            parse_args(&["notes.md".into()]).unwrap(),
            Command::Both {
                input: PathBuf::from("notes.md"),
                ai: None
            }
        );
        assert_eq!(
            parse_args(&["check".into(), "notes.md".into()]).unwrap(),
            Command::Check {
                input: PathBuf::from("notes.md")
            }
        );
        assert_eq!(
            parse_args(&["polish".into(), "notes.md".into(), "-o".into(), "out.md".into()]).unwrap(),
            Command::Polish {
                input: PathBuf::from("notes.md"),
                out: Some(PathBuf::from("out.md")),
                ai: None
            }
        );
    }

    #[test]
    fn parses_ai_flags_anywhere_and_rejects_orphans() {
        let a = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(
            parse_args(&a(&["notes.md", "--ai", "cloud", "--style", "blog"])).unwrap(),
            Command::Both {
                input: PathBuf::from("notes.md"),
                ai: Some(AiOpts { backend: Backend::Cloud, model: None, style: Style::Blog })
            }
        );
        assert_eq!(
            parse_args(&a(&["polish", "--ai", "local", "--model", "qwen3.5", "a.docx", "-o", "b.docx"])).unwrap(),
            Command::Polish {
                input: PathBuf::from("a.docx"),
                out: Some(PathBuf::from("b.docx")),
                ai: Some(AiOpts { backend: Backend::Local, model: Some("qwen3.5".into()), style: Style::General })
            }
        );
        assert!(parse_args(&a(&["notes.md", "--model", "x"])).is_err());
        assert!(parse_args(&a(&["notes.md", "--ai", "mars"])).is_err());
        assert!(parse_args(&a(&["notes.md", "--ai"])).is_err());
    }

    #[test]
    fn end_to_end_polish_never_overwrites_input_and_check_includes_disclaimer() {
        let original = b"It is important to note that we cannot utilize this tool in order to test everything.";
        let (dir, input) = temp_file("sample.txt", original);

        let check_out = run(Command::Check {
            input: input.clone(),
        })
        .unwrap();
        assert!(check_out.contains("estimate, not proof"));

        let polish_out = run(Command::Both {
            input: input.clone(),
            ai: None,
        })
        .unwrap();
        assert!(polish_out.contains("sample.polished.txt"));
        assert!(polish_out.contains("estimate, not proof"));

        // Input remains untouched while .polished.txt gets rewritten prose.
        assert_eq!(fs::read(&input).unwrap(), original);
        let polished_path = dir.join("sample.polished.txt");
        let polished_text = fs::read_to_string(&polished_path).unwrap();
        assert!(polished_text.contains("can't"));
        assert!(polished_text.contains("use"));

        // Explicit --out equal to input must fail cleanly.
        let err = run(Command::Polish {
            input: input.clone(),
            out: Some(input.clone()),
            ai: None,
        })
        .unwrap_err();
        assert!(err.contains("refusing to overwrite"));

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn parses_evolve_flags_and_rejects_bad_args() {
        let a = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(
            parse_args(&a(&["evolve", "samples.jsonl"])).unwrap(),
            Command::Evolve {
                input: PathBuf::from("samples.jsonl"),
                seed: 42,
                generations: 25,
            }
        );
        assert_eq!(
            parse_args(&a(&["evolve", "samples.tsv", "--seed", "9", "--generations", "12"])).unwrap(),
            Command::Evolve {
                input: PathBuf::from("samples.tsv"),
                seed: 9,
                generations: 12,
            }
        );
        assert!(parse_args(&a(&["evolve"])).is_err());
        assert!(parse_args(&a(&["evolve", "a.tsv", "--seed", "abc"])).is_err());
        assert!(parse_args(&a(&["evolve", "a.tsv", "--generations", "0"])).is_err());
        assert!(parse_args(&a(&["evolve", "a.tsv", "--bogus"])).is_err());
        assert!(parse_args(&a(&["evolve", "a.tsv", "b.tsv"])).is_err());
    }

    #[test]
    fn version_and_help_include_news_and_evolve() {
        let ver = run(Command::Version).unwrap();
        assert!(ver.contains(env!("CARGO_PKG_VERSION")));
        assert!(ver.contains(NEWS));
        let help = run(Command::Help).unwrap();
        assert!(help.contains(NEWS));
        assert!(help.contains("evolve"));
    }

    #[test]
    fn check_prints_flagged_sentences_and_evolve_runs_on_jsonl_and_rejects_bad_files() {
        let sample = b"Furthermore, this reliable workflow underscores real-world gains.";
        let (dir, input) = temp_file("flag.txt", sample);
        let out = run(Command::Check { input }).unwrap();
        assert!(out.contains("AI-vocab words:"));
        assert!(out.contains("Flagged sentences (1):"));
        assert!(out.contains("Reason:"));
        assert!(out.contains("estimate, not proof"));

        let missing = dir.join("missing.jsonl");
        let err = run(Command::Evolve {
            input: missing,
            seed: 1,
            generations: 2,
        })
        .unwrap_err();
        assert!(err.contains("cannot read"));

        let jsonl = "\u{feff}{\"label\":\"ai\",\"text\":\"Furthermore, organizations utilize comprehensive templates.\"}\n\
{\"label\":\"ai\",\"text\":\"Moreover, leaders leverage robust practices to facilitate collaboration.\"}\n\
{\"label\":\"human\",\"text\":\"I burnt the toast again and didn't notice until the alarm rang.\"}\n\
{\"label\":\"human\",\"text\":\"We're heading out after lunch once I find my keys.\"}\n";
        let eval_path = dir.join("eval.jsonl");
        fs::write(&eval_path, jsonl).unwrap();
        let ev_out = run(Command::Evolve {
            input: eval_path.clone(),
            seed: 42,
            generations: 4,
        })
        .unwrap();
        assert!(ev_out.contains("Decision:"));
        assert!(ev_out.contains("not calibration"));
        assert_eq!(fs::read_to_string(&eval_path).unwrap(), jsonl);

        let bad_path = dir.join("bad.tsv");
        fs::write(&bad_path, "ai\tonly one class\n").unwrap();
        let bad_err = run(Command::Evolve {
            input: bad_path,
            seed: 1,
            generations: 2,
        })
        .unwrap_err();
        assert!(bad_err.contains("both human and ai"));

        let clean_path = dir.join("clean.txt");
        fs::write(&clean_path, "Simple toast and warm tea.").unwrap();
        let clean_out = run(Command::Check { input: clean_path }).unwrap();
        assert!(clean_out.contains("AI-vocab words: 0 (0.0/100w, weight sum 0.0)"));
        assert!(!clean_out.contains("-0.0"));

        fs::remove_dir_all(&dir).ok();
    }
}
