//! Printers of a Mac or of Linux, by way of CUPS: its programs say what printers there are and
//! what they can do, and take a PDF to print.

use super::{About, Fit, Job, Paper, Printer, Sides, Turn};

/// The sizes of the papers that are common, in points.
const SIZES: [(&str, f32, f32); 10] = [("A3", 842.0, 1191.0), ("A4", 595.0, 842.0), ("A5", 420.0, 595.0), ("A6", 298.0, 420.0), ("B5", 499.0, 709.0), ("Letter", 612.0, 792.0), ("Legal", 612.0, 1008.0), ("Tabloid", 792.0, 1224.0), ("Executive", 522.0, 756.0), ("Statement", 396.0, 612.0)];

/// The printers, from what `lpstat -e` and `lpstat -d` say.
fn listed(names: &str, default: &str) -> Vec<Printer> {
    let first = default.lines().find_map(|l| l.split_once(": ")).map_or("", |d| d.1.trim());
    // A name that looks like an option is none that CUPS makes.
    names.lines().map(str::trim).filter(|n| !n.is_empty() && !n.starts_with('-') && !n.contains(char::is_whitespace)).map(|n| Printer { name: n.into(), default: n == first }).collect()
}

/// What a printer can do, from what `lpoptions -l` says: a line for each option, `Duplex/2-Sided
/// Printing: *None DuplexNoTumble`, the choice in force with a star.
fn able(options: &str) -> About {
    let mut a = About { colour: true, both: false, papers: Vec::new(), paper: String::new(), size: (595.0, 842.0), edges: [12.0; 4] };
    for line in options.lines() {
        let Some((key, choices)) = line.split_once(':') else { continue };
        let key = key.split('/').next().unwrap_or("").trim();
        let choices: Vec<&str> = choices.split_whitespace().collect();
        let plain = |c: &str| c.trim_start_matches('*').to_string();
        match key {
            "Duplex" | "sides" => a.both = choices.iter().any(|c| !matches!(plain(c).as_str(), "None" | "one-sided")),
            "ColorModel" | "print-color-mode" => a.colour = choices.iter().any(|c| !matches!(plain(c).to_ascii_lowercase().as_str(), "gray" | "grayscale" | "monochrome" | "blackandwhite" | "devicegray")),
            "PageSize" | "media" => {
                for c in &choices {
                    let id = plain(c);
                    let size = SIZES.iter().find(|s| s.0 == id).map(|s| (s.1, s.2));
                    if c.starts_with('*') {
                        (a.paper, a.size) = (id.clone(), size.unwrap_or(a.size));
                    }
                    if let Some(size) = size {
                        a.papers.push(Paper { name: id.clone(), id, size });
                    }
                }
            }
            _ => {}
        }
    }
    a
}

/// What `lp` is told of a job; the file comes after.
fn words(job: &Job) -> Vec<String> {
    let mut out: Vec<String> = ["-d", &job.printer, "-n", &job.copies.to_string(), "-t", &job.title].map(String::from).to_vec();
    let mut option = |o: String| out.extend(["-o".to_string(), o]);
    option(format!("collate={}", job.collate));
    option(format!("sides={}", match job.sides { Sides::One => "one-sided", Sides::Long => "two-sided-long-edge", Sides::Short => "two-sided-short-edge" }));
    if !job.colour {
        option("print-color-mode=monochrome".into());
    }
    match job.fit {
        Fit::Area | Fit::Paper => {
            option("fit-to-page".into());
            option("print-scaling=fit".into());
        }
        Fit::Scale(k) => {
            option("print-scaling=none".into());
            if (k - 1.0).abs() > 0.001 {
                option(format!("natural-scaling={}", (k * 100.0).round()));
            }
        }
    }
    match job.turn {
        Turn::Auto => {}
        Turn::Upright => option("orientation-requested=3".into()),
        Turn::Sideways => option("orientation-requested=4".into()),
    }
    if !job.paper.is_empty() && job.paper.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')) {
        option(format!("media={}", job.paper));
    }
    out
}

#[cfg(all(unix, not(test)))]
pub struct Cups;

#[cfg(all(unix, not(test)))]
mod live {
    use super::*;
    use crate::print::{Pages, Progress, Spooler};
    use std::io::Write;
    use std::process::{Command, Stdio};

    fn said(program: &str, words: &[&str]) -> Result<String, String> {
        let out = Command::new(program).args(words).env("LC_ALL", "C").stdin(Stdio::null()).output().map_err(|_| "There is no printing system (CUPS) here".to_string())?;
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    impl Spooler for Cups {
        fn printers(&self) -> Result<Vec<Printer>, String> {
            Ok(listed(&said("lpstat", &["-e"])?, &said("lpstat", &["-d"])?))
        }

        fn about(&self, printer: &str) -> Result<About, String> {
            if printer.starts_with('-') {
                return Err("There is no such printer".into());
            }
            Ok(able(&said("lpoptions", &["-p", printer, "-l"])?))
        }

        fn print(&self, job: &Job, pages: &mut dyn Pages, progress: &Progress) -> Result<(), String> {
            if job.printer.starts_with('-') {
                return Err("There is no such printer".into());
            }
            let pdf = pages.pdf(&job.pages)?;
            // Once it is with the printing system it is that one's to stop.
            progress.step()?;
            let mut lp = Command::new("lp").args(words(job)).env("LC_ALL", "C").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|_| "There is no printing system (CUPS) here".to_string())?;
            let sent = lp.stdin.take().map_or(Ok(()), |mut to| to.write_all(&pdf));
            let out = lp.wait_with_output().map_err(|e| e.to_string())?;
            if !out.status.success() {
                let why = String::from_utf8_lossy(&out.stderr).trim().chars().take(300).collect::<String>();
                return Err(if why.is_empty() { "The printer did not take it".into() } else { why });
            }
            sent.map_err(|e| e.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::print::tests::job;

    #[test]
    fn what_cups_says_of_printers_is_read() {
        let got = listed("Office\nHome_Laser\n-o\n", "system default destination: Home_Laser\n");
        assert_eq!(got, [Printer { name: "Office".into(), default: false }, Printer { name: "Home_Laser".into(), default: true }]);
        assert_eq!(listed("", "no system default destination\n"), []);
        let a = able("PageSize/Media Size: Letter *A4 Custom.WIDTHxHEIGHT\nDuplex/2-Sided Printing: *None DuplexNoTumble DuplexTumble\nColorModel/Color Mode: *Gray\nnonsense\n");
        assert_eq!((a.both, a.colour, a.paper.as_str(), a.size, a.papers.len()), (true, false, "A4", (595.0, 842.0), 2));
        let a = able("Duplex/Double-Sided: *None\nColorModel/Colour: *RGB Gray\n");
        assert_eq!((a.both, a.colour, a.papers.len()), (false, true, 0));
    }

    #[test]
    fn a_job_is_told_to_lp() {
        let of = |j: &Job| words(j).join(" ");
        assert_eq!(of(&job()), "-d Good one -n 1 -t A title -o collate=true -o sides=one-sided -o fit-to-page -o print-scaling=fit");
        let j = Job { copies: 3, collate: false, sides: Sides::Short, colour: false, fit: Fit::Scale(0.5), turn: Turn::Sideways, paper: "A4".into(), ..job() };
        assert_eq!(of(&j), "-d Good one -n 3 -t A title -o collate=false -o sides=two-sided-short-edge -o print-color-mode=monochrome -o print-scaling=none -o natural-scaling=50 -o orientation-requested=4 -o media=A4");
        // What is no name of a paper is not handed on.
        assert!(!of(&Job { paper: "A4 -o raw".into(), ..job() }).contains("raw"));
    }
}
