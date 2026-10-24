use clap::{Parser, Subcommand, ValueEnum};
use nanny_payroll::{calculate, FilingStatus, PayFrequency, PayrollInput};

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
    /// Show the hardcoded 2026 rates used
    Rates,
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

    match cli.command {
        Commands::Rates => print_rates(),
        Commands::Calc(args) => run_calc(args),
    }
}

fn run_calc(args: CalcArgs) {
    let gross = if let Some(g) = args.gross {
        g
    } else if let Some(rate) = args.rate {
        let regular = args.hours * rate;
        let ot = args.overtime_hours * rate * 1.5;
        regular + ot
    } else {
        eprintln!("Error: provide either --gross or --rate + --hours");
        std::process::exit(1);
    };

    if gross <= 0.0 {
        eprintln!("Error: gross pay must be positive");
        std::process::exit(1);
    }

    let input = PayrollInput {
        gross_pay: gross,
        ytd_gross_before: args.ytd,
        filing_status: args.filing.into(),
        pay_frequency: args.frequency.into(),
        include_income_tax_estimates: args.include_income_tax_estimates,
    };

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
    println!("- FICA, SDI, SUI/ETT/FUTA are calculated exactly using 2026 rates and caps.");
    println!("- Income tax estimates are rough annualized bracket method. Use official tables for actual withholding.");
    println!("- Federal income tax withholding is not required for household employers unless employee requests it.");
    println!("- No San Diego city income tax withholding applies.");
    println!("- This is an estimation tool only. Not advice. Consult a payroll professional or use EDD/IRS tools.");
}

fn print_rates() {
    println!("2026 Rates used by this calculator (San Diego / CA nanny payroll):");
    println!();
    println!("Federal:");
    println!("  Social Security wage base: $184,500");
    println!("  SS employee/employer: 6.2% each");
    println!("  Medicare: 1.45% each (uncapped)");
    println!("  Additional Medicare (employee only): 0.9% over $200k");
    println!("  FUTA (effective after credit): 0.6% on first $7,000");
    println!("  Household FICA threshold: $3,000 cash wages/year");
    println!();
    println!("California:");
    println!("  SDI (employee): 1.3% (uncapped since 2024)");
    println!("  SUI (new employer): 3.4% on first $7,000");
    println!("  ETT: 0.1% on first $7,000");
    println!();
    println!("Local (San Diego): none for payroll withholding.");
    println!();
    println!("See IRS Pub 926, EDD DE 8829, and withholding schedules for official details.");
}
