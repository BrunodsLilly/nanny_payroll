use clap::{Parser, Subcommand, ValueEnum};
use nanny_payroll::{FilingStatus, PayFrequency, PayRequest, Rates, calculate, dollars, pct};

#[derive(Parser)]
#[command(name = "nanny-payroll", version, about = "Nanny payroll calculator (San Diego / CA household employer, 2026 rates)")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Calculate payroll for one pay period
    Calc(CalcArgs),
    /// Show the rates in effect (built-in 2026 defaults plus any overrides)
    Rates {
        #[command(flatten)]
        rates: RatesArgs,
        /// Print as JSON, usable as a --rates-file template.
        #[arg(long)]
        json: bool,
    },
}

#[derive(clap::Args)]
struct CalcArgs {
    /// Hourly rate (use with --hours). Ignored if --gross provided.
    #[arg(long)]
    rate: Option<f64>,

    /// Regular hours worked this period.
    #[arg(long, default_value_t = 0.0)]
    hours: f64,

    /// Overtime hours (paid at 1.5x). Simple multiplier; real CA OT rules are daily + weekly.
    #[arg(long, default_value_t = 0.0)]
    overtime_hours: f64,

    /// Direct gross pay for the period (overrides hourly calculation).
    #[arg(long)]
    gross: Option<f64>,

    /// Year-to-date gross pay before this period (affects wage base caps).
    #[arg(long, default_value_t = 0.0)]
    ytd: f64,

    /// Pay frequency for annualization of income tax estimates.
    #[arg(long, value_enum, default_value_t = FreqArg::Biweekly)]
    frequency: FreqArg,

    /// Filing status (affects income tax bracket estimates).
    #[arg(long, value_enum, default_value_t = StatusArg::Single)]
    filing: StatusArg,

    /// Include rough estimates for federal and CA state income tax withholding.
    /// Note: For household employers, federal income tax withholding is optional unless requested.
    #[arg(long, default_value_t = false)]
    include_income_tax_estimates: bool,

    #[command(flatten)]
    rates: RatesArgs,
}

/// Rate overrides, applied over the built-in 2026 defaults.
#[derive(clap::Args)]
struct RatesArgs {
    /// JSON file of rate overrides; omitted fields keep the 2026 defaults.
    #[arg(long, value_name = "FILE")]
    rates_file: Option<std::path::PathBuf>,

    /// FUTA credit reduction as a fraction (California 2026: 0.015; full-credit states: 0).
    #[arg(long)]
    futa_credit_reduction: Option<f64>,

    /// CA SUI rate as a fraction, from your EDD rate notice (new employers: 0.034).
    #[arg(long)]
    sui_rate: Option<f64>,
}

#[derive(Clone, Copy, ValueEnum)]
enum FreqArg {
    Weekly,
    Biweekly,
    Semimonthly,
    Monthly,
}

impl From<FreqArg> for PayFrequency {
    fn from(f: FreqArg) -> Self {
        match f {
            FreqArg::Weekly => PayFrequency::Weekly,
            FreqArg::Biweekly => PayFrequency::BiWeekly,
            FreqArg::Semimonthly => PayFrequency::SemiMonthly,
            FreqArg::Monthly => PayFrequency::Monthly,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum StatusArg {
    Single,
    Mfj,
}

impl From<StatusArg> for FilingStatus {
    fn from(s: StatusArg) -> Self {
        match s {
            StatusArg::Single => FilingStatus::Single,
            StatusArg::Mfj => FilingStatus::MarriedFilingJointly,
        }
    }
}

fn main() {
    let cli = Cli::parse();

    let result = match cli.command {
        Commands::Rates { rates, json } => load_rates(&rates).map(|r| print_rates(&r, json)),
        Commands::Calc(args) => run_calc(args),
    };
    if let Err(e) = result {
        eprintln!("Error: {e}");
        std::process::exit(1);
    }
}

/// Built-in 2026 rates, then the rates file (partial JSON), then individual flags.
fn load_rates(args: &RatesArgs) -> Result<Rates, String> {
    let mut rates = match &args.rates_file {
        Some(path) => {
            let text = std::fs::read_to_string(path)
                .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?
        }
        None => Rates::default(),
    };
    if let Some(v) = args.futa_credit_reduction {
        rates.futa_credit_reduction = v;
    }
    if let Some(v) = args.sui_rate {
        rates.sui_rate = v;
    }
    rates.validate().map_err(|e| e.to_string())?;
    Ok(rates)
}

fn run_calc(args: CalcArgs) -> Result<(), String> {
    let rates = load_rates(&args.rates)?;
    let request = PayRequest {
        gross: args.gross,
        rate: args.rate,
        hours: args.hours,
        overtime_hours: args.overtime_hours,
        ytd: args.ytd,
        frequency: Some(args.frequency.into()),
        filing: Some(args.filing.into()),
        include_income_tax_estimates: args.include_income_tax_estimates,
        rates: Some(rates),
    };
    let input = request.into_input().map_err(|e| e.to_string())?;
    let result = calculate(&input);

    println!("\n=== Nanny Payroll Calculation (San Diego, CA - 2026) ===");
    println!("Period gross: ${:.2}", result.gross);
    println!("Frequency: {}", input.pay_frequency.name());
    if args.rate.is_some() {
        println!("(Calculated from rate/hours + OT @1.5x)");
    }
    println!();
    println!("{}", result);

    println!("\nNotes:");
    println!("- FICA, SDI, SUI/ETT/FUTA use the rates shown above (see `rates`); verify them each year.");
    println!("- Income tax estimates are rough annualized bracket method. Use official tables for actual withholding.");
    println!("- Federal income tax withholding is not required for household employers unless employee requests it.");
    println!("- No San Diego city income tax withholding applies.");
    println!("- This is an estimation tool only. Not advice. Consult a payroll professional or use EDD/IRS tools.");
    Ok(())
}

fn print_rates(r: &Rates, json: bool) {
    if json {
        println!("{}", serde_json::to_string_pretty(r).expect("Rates serializes"));
        return;
    }
    println!("Rates used by this calculator (defaults: 2026 San Diego / CA nanny payroll):");
    println!();
    println!("Federal:");
    println!("  Social Security wage base: {}", dollars(r.ss_wage_base));
    println!("  SS employee/employer: {} each", pct(r.ss_rate));
    println!("  Medicare: {} each (uncapped)", pct(r.medicare_rate));
    println!(
        "  Additional Medicare (employee only): {} over {}",
        pct(r.addl_medicare_rate),
        dollars(r.addl_medicare_threshold)
    );
    println!(
        "  FUTA: {} - ({} credit - {} credit reduction) = {} on first {}",
        pct(r.futa_rate),
        pct(r.futa_max_credit),
        pct(r.futa_credit_reduction),
        pct(r.futa_effective_rate()),
        dollars(r.futa_wage_base)
    );
    println!("  Household FICA threshold: $3,000 cash wages/year (not enforced)");
    println!();
    println!("California:");
    println!("  SDI (employee): {} (uncapped since 2024)", pct(r.sdi_rate));
    println!("  SUI: {} on first {} (3.4% is the new-employer rate; use your EDD notice)", pct(r.sui_rate), dollars(r.ca_ui_wage_base));
    println!("  ETT: {} on first {}", pct(r.ett_rate), dollars(r.ca_ui_wage_base));
    println!();
    println!("Local (San Diego): none for payroll withholding.");
    println!();
    println!("Override with --rates-file FILE (JSON; `rates --json` prints a template) or the flags.");
    println!("See IRS Pub 926, EDD DE 8829, and withholding schedules for official details.");
}
