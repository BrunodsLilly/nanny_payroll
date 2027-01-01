//! `nanny`: the same payroll core as the web app, driven from a terminal.
//!
//!   nanny preview --rate 25 --hours 40 [--daily-ot 2] [--date 2026-06-05] [--no-federal] [--no-california] [--allowances 1]
//!   nanny record  --data payroll.json --hours 40 [--date ...] [--sent 807.89]
//!   nanny history --data payroll.json
//!   nanny year    --data payroll.json [--year 2026]
//!
//! `--data` is a backup file downloaded from the web app (or a new file). Settings come from it.

mod file_store;

use file_store::{FileStore, SystemClock, TimeIds};
use nanny_app::{Clock, Payroll, Profile, SettingsStore};
use nanny_domain::{Cents, Date, Hours, PayResult, PaySettings, WeekInput};
use std::collections::HashMap;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(out) => {
            print!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

struct Opts {
    values: HashMap<String, String>,
    flags: Vec<String>,
}

impl Opts {
    fn parse(args: &[String]) -> Result<Opts, String> {
        let mut values = HashMap::new();
        let mut flags = Vec::new();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            let key = a
                .strip_prefix("--")
                .ok_or(format!("unexpected argument {a}"))?;
            if key.starts_with("no-") {
                flags.push(key.to_string());
            } else {
                let v = it.next().ok_or(format!("--{key} needs a value"))?;
                values.insert(key.to_string(), v.clone());
            }
        }
        Ok(Opts { values, flags })
    }

    fn get(&self, k: &str) -> Option<&str> {
        self.values.get(k).map(String::as_str)
    }

    fn hours(&self, k: &str) -> Result<Hours, String> {
        self.get(k).map_or(Ok(Hours::ZERO), |v| {
            Hours::parse(v).ok_or(format!("--{k}: not hours: {v}"))
        })
    }

    fn week(&self) -> Result<WeekInput, String> {
        let pay_date = match self.get("date") {
            Some(d) => Date::parse(d).ok_or(format!("--date: not a date: {d}"))?,
            None => SystemClock.today(),
        };
        let amount_sent = match self.get("sent") {
            Some(s) => Some(Cents::parse(s).ok_or(format!("--sent: not an amount: {s}"))?),
            None => None,
        };
        Ok(WeekInput {
            pay_date,
            hours: self.hours("hours")?,
            daily_overtime: self.hours("daily-ot")?,
            sick_hours_used: self.hours("sick")?,
            bonus: Cents::ZERO,
            amount_sent,
            note: self.get("note").unwrap_or_default().to_string(),
            period_start: self.date("period-start")?,
            period_end: self.date("period-end")?,
        })
    }

    fn date(&self, k: &str) -> Result<Option<Date>, String> {
        self.get(k).map_or(Ok(None), |d| {
            Date::parse(d)
                .map(Some)
                .ok_or(format!("--{k}: not a date: {d}"))
        })
    }
}

fn run(args: &[String]) -> Result<String, String> {
    let (cmd, rest) = args.split_first().ok_or(USAGE)?;
    let o = Opts::parse(rest)?;
    let e = |e: nanny_app::AppError| e.to_string();
    match cmd.as_str() {
        "preview" => {
            let rate = o.get("rate").ok_or("--rate is required")?;
            let pay = PaySettings {
                hourly_rate: Cents::parse(rate).ok_or("--rate: not an amount")?,
                withhold_federal: !o.flags.iter().any(|f| f == "no-federal"),
                withhold_california: !o.flags.iter().any(|f| f == "no-california"),
                ca_allowances: o.get("allowances").map_or(Ok(1), |a| {
                    a.parse().map_err(|_| "--allowances: whole number")
                })?,
                ..PaySettings::default()
            };
            let dir =
                std::env::temp_dir().join(format!("nanny-preview-{}.json", std::process::id()));
            let store = FileStore::new(&dir);
            pollster::block_on(store.save(&Profile {
                pay,
                ..Profile::default()
            }))
            .map_err(|e| e.to_string())?;
            let app = Payroll::new(FileStore::new(&dir), store, SystemClock, TimeIds::default());
            let r = pollster::block_on(app.preview(&o.week()?, None)).map_err(e);
            let _ = std::fs::remove_file(&dir);
            Ok(slip(&r?))
        }
        "record" | "history" | "year" => {
            let path = o.get("data").ok_or("--data is required")?;
            let app = Payroll::new(
                FileStore::new(path),
                FileStore::new(path),
                SystemClock,
                TimeIds::default(),
            );
            match cmd.as_str() {
                "record" => {
                    let run = pollster::block_on(app.record(o.week()?, None)).map_err(e)?;
                    Ok(format!(
                        "Saved {} ({}).\n{}",
                        run.id,
                        run.input.pay_date,
                        slip(&run.result)
                    ))
                }
                "history" => {
                    let runs = pollster::block_on(app.history()).map_err(e)?;
                    let mut s = String::from("pay date      hours        gross          net\n");
                    for r in runs {
                        s += &format!(
                            "{}  {:>7}  {:>11}  {:>11}\n",
                            r.input.pay_date,
                            r.input.hours.to_string(),
                            r.result.gross.to_string(),
                            r.result.net.to_string()
                        );
                    }
                    Ok(s)
                }
                _ => {
                    let y = o.get("year").map_or(Ok(SystemClock.today().year), |y| {
                        y.parse().map_err(|_| "--year: a year")
                    })?;
                    let s = pollster::block_on(app.year_summary(y)).map_err(e)?;
                    let t = &s.year_total;
                    Ok(format!(
                        "{y}: {} weeks, {} hours\nGross {}\nWithheld {} (net {})\nOwed to the IRS {}\nOwed to the EDD {}\n",
                        t.pay_runs,
                        t.hours,
                        t.gross,
                        t.withheld,
                        t.net,
                        t.irs_total(),
                        t.edd_total()
                    ))
                }
            }
        }
        _ => Err(USAGE.into()),
    }
}

const USAGE: &str = "usage: nanny preview|record|history|year [options]  (see the README)";

fn slip(r: &PayResult) -> String {
    let mut s = String::new();
    let mut line = |label: &str, c: Cents| s += &format!("{label:<28}{:>12}\n", c.to_string());
    line("Gross pay", r.gross);
    line("Social Security", r.social_security);
    line("Medicare", r.medicare);
    line("CA SDI", r.sdi);
    line("Federal income tax", r.federal_income_tax);
    line("CA income tax", r.california_income_tax);
    line("Net pay", r.net);
    line("Employer taxes", r.employer_taxes);
    line("Move to tax savings", r.set_aside);
    for w in &r.warnings {
        s += &format!("warning: {}\n", w.message());
    }
    s
}
