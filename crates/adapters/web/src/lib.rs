//! Driving adapter: the payroll core in the browser. Hash routes render Maud HTML into
//! `#app`; one delegated listener per event type turns form submits and clicks into use-case
//! calls. Storage is the IndexedDB adapter; the clock and ids come from the browser. The
//! archive is the optional Google Drive copy (see [`drive`]), off unless a client id is built
//! in and the owner connects; and the optional encrypted cloud copy on the owner's AWS (see
//! [`cloud`]), off unless its API and sign-in are built in. PDFs (for downloads and the Drive copy) come from
//! `nanny_render_pdf`, inside this same WebAssembly module.

mod cloud;
mod downloads;
mod drive;
mod forms;
mod platform;
mod times;
mod views;

use cloud::{CloudBlobs, Space};
use drive::{Drive, DriveBlobs};
use maud::Html;
use nanny_app::{AppError, Payroll};
use nanny_archive_files::{FilesArchive, NannyArchive, SharedArchive};
use nanny_domain::{Date, WeekInput, years_with_runs};
use nanny_render::HtmlRenderer;
use nanny_render_pdf::PdfRenderer;
use nanny_store_indexeddb::IndexedDbStore;
use platform::{BrowserClock, BrowserIds, by_id, confirm, document, go, hash, set_html};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Event, HtmlFormElement, HtmlInputElement};

type App = Payroll<
    IndexedDbStore,
    IndexedDbStore,
    BrowserClock,
    BrowserIds,
    (
        (
            FilesArchive<DriveBlobs, HtmlRenderer, PdfRenderer>,
            SharedArchive<DriveBlobs, PdfRenderer, BrowserClock>,
        ),
        (
            FilesArchive<CloudBlobs, HtmlRenderer, PdfRenderer>,
            NannyArchive<CloudBlobs, PdfRenderer>,
        ),
    ),
>;

thread_local! {
    static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) };
}

fn app() -> Rc<App> {
    APP.with(|a| a.borrow().clone()).expect("app started")
}

#[wasm_bindgen(start)]
pub fn start() {
    // An answer from Google's sign-in leaves the URL before anything else reads it.
    let oauth = drive::client_id().and_then(|_| drive::take_oauth_answer());
    // So do Cognito's answer and the key in her link.
    let code = cloud::config().and_then(|_| cloud::take_code_answer());
    let her_key = cloud::config().and_then(|_| cloud::take_key_link());
    spawn_local(async move {
        match IndexedDbStore::open().await {
            Ok(store) => {
                let drive = match drive::client_id() {
                    Some(id) => Some(Drive::open(id, store.clone()).await),
                    None => None,
                };
                let cloud = match cloud::config() {
                    Some(cfg) => Some(cloud::Cloud::open(cfg, store.clone()).await),
                    None => None,
                };
                let mut key_problem = None;
                if let (Some(c), Some(k)) = (&cloud, her_key) {
                    key_problem = match k {
                        Some(k) => c.take_her_key(k).await.err(),
                        None => Some("That link is damaged. Ask for a new one.".to_string()),
                    };
                }
                let archive = (
                    (
                        FilesArchive::new(
                            DriveBlobs(drive.clone()),
                            HtmlRenderer,
                            downloads::pdf_renderer(),
                        ),
                        SharedArchive::new(
                            DriveBlobs(drive.clone()),
                            downloads::pdf_renderer(),
                            BrowserClock,
                        ),
                    ),
                    (
                        FilesArchive::new(
                            CloudBlobs(cloud.clone(), Space::Owner),
                            HtmlRenderer,
                            downloads::pdf_renderer(),
                        ),
                        NannyArchive::new(
                            CloudBlobs(cloud.clone(), Space::Nanny),
                            downloads::pdf_renderer(),
                        ),
                    ),
                );
                let app = Payroll::new(store.clone(), store, BrowserClock, BrowserIds)
                    .with_archive(archive);
                APP.with(|a| *a.borrow_mut() = Some(Rc::new(app)));
                platform::request_persistent_storage();
                listen();
                route().await;
                if let Some(e) = key_problem {
                    flash_error(&e);
                }
                if let (Some(d), Some(answer)) = (drive, oauth) {
                    d.finish_sign_in(answer).await;
                }
                if let (Some(c), Some(answer)) = (cloud, code) {
                    c.finish_sign_in(answer).await;
                }
            }
            Err(e) => set_html(
                "app",
                &views::error(&format!("{e}. This page needs browser storage to work."))
                    .into_string(),
            ),
        }
    });
}

fn on(event: &str, f: impl Fn(Event) + 'static) {
    let cb = Closure::<dyn Fn(Event)>::new(f);
    let _ = document().add_event_listener_with_callback(event, cb.as_ref().unchecked_ref());
    cb.forget();
}

fn listen() {
    let win = platform::window();
    let cb = Closure::<dyn Fn()>::new(|| spawn_local(route()));
    let _ = win.add_event_listener_with_callback("hashchange", cb.as_ref().unchecked_ref());
    cb.forget();

    // A page left open overnight still shows yesterday when the phone wakes up.
    on("visibilitychange", |_| spawn_local(refresh_today()));

    on("submit", |e: Event| {
        let Some(form) = e
            .target()
            .and_then(|t| t.dyn_into::<HtmlFormElement>().ok())
        else {
            return;
        };
        let kind = form.get_attribute("data-form").unwrap_or_default();
        e.prevent_default();
        spawn_local(async move {
            match kind.as_str() {
                "run" => save_run(&form).await,
                "settings" => save_settings(&form).await,
                "workday" => save_workday(&form).await,
                "cloud-recover" => cloud_recover(&form).await,
                "cloud-confirm" => cloud_confirm(&form).await,
                _ => {}
            }
        });
    });

    on("input", |e: Event| {
        let in_run_form = e
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|el| el.closest("form[data-form=run]").ok().flatten())
            .is_some();
        if in_run_form {
            spawn_local(update_preview());
        }
    });

    on("click", |e: Event| {
        let Some(el) = e
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|el| el.closest("[data-action]").ok().flatten())
        else {
            return;
        };
        let action = el.get_attribute("data-action").unwrap_or_default();
        let id = el.get_attribute("data-id").unwrap_or_default();
        if action == "use-times" {
            return use_times(&el);
        }
        let year = el
            .get_attribute("data-year")
            .and_then(|y| y.parse::<i32>().ok());
        spawn_local(async move {
            let done = match (action.as_str(), year) {
                ("download-pdf", _) => downloads::statement(&id).await,
                ("share-pdf", _) => downloads::share_statement(&id).await,
                ("download-year-pdf", Some(y)) => downloads::year(y).await,
                ("download-statements-pdf", Some(y)) => downloads::statements(y).await,
                ("download-csv", Some(y)) => downloads::csv(y).await,
                ("download-w2-pdf", Some(y)) => downloads::w2_copies(y).await,
                ("download-w2-entry-pdf", Some(y)) => downloads::w2_entry_sheet(y).await,
                ("mine-w2", Some(y)) => match cloud::cloud() {
                    Some(c) => c.download_her_w2(y).await.map_err(AppError::BadFile),
                    None => Ok(()),
                },
                ("mine-pdf", _) => match cloud::cloud() {
                    Some(c) => c.download_hers(&id).await.map_err(AppError::BadFile),
                    None => Ok(()),
                },
                _ => Ok(()),
            };
            if let Err(e) = done {
                return flash_error(&e.to_string());
            }
            match action.as_str() {
                "print" => {
                    let _ = platform::window().print();
                }
                "export" => export().await,
                "delete" => delete(&id).await,
                "arrived" => tapped(app().arrived(platform::now()).await).await,
                "left" => tapped(app().left(platform::now()).await).await,
                "delete-workday" => delete_workday(&id).await,
                "share-times" => share_times().await,
                "drive-connect" => {
                    if let Some(d) = drive::drive() {
                        d.connect();
                    }
                }
                "drive-sync" => {
                    if let Some(d) = drive::drive() {
                        d.sync(true).await;
                    }
                }
                "cloud-signin" => {
                    if let Some(c) = cloud::cloud() {
                        c.sign_in();
                    }
                }
                "cloud-signout" => {
                    if let Some(c) = cloud::cloud() {
                        c.sign_out().await;
                    }
                }
                "cloud-setup" => {
                    if let Some(c) = cloud::cloud() {
                        show(c.propose_keys());
                    }
                }
                "cloud-sync" => {
                    if let Some(c) = cloud::cloud() {
                        c.sync(true).await;
                    }
                }
                "mine-passkey" => {
                    if let Some(c) = cloud::cloud() {
                        c.add_passkey();
                    }
                }
                "mine-passkey-no" => {
                    if let Some(c) = cloud::cloud() {
                        c.passkey_answered();
                        route().await;
                    }
                }
                "cloud-restore" => cloud_restore().await,
                "cloud-rotate" => {
                    if let Some(c) = cloud::cloud()
                        && confirm(
                            "Replace her key? Her current link stops working, and you show her the new one.",
                        )
                    {
                        match c.rotate().await {
                            Ok(()) => go("#/cloud/link"),
                            Err(e) => flash_error(&e),
                        }
                    }
                }
                "drive-disconnect" => {
                    if let Some(d) = drive::drive()
                        && confirm(
                            "Disconnect Google Drive? This page stops saving there. The files already in your Drive stay there.",
                        )
                    {
                        d.disconnect().await;
                    }
                }
                _ => {}
            }
        });
    });

    on("change", |e: Event| {
        let Some(input) = e
            .target()
            .and_then(|t| t.dyn_into::<HtmlInputElement>().ok())
        else {
            return;
        };
        let Some(kind) = input.get_attribute("data-import") else {
            return;
        };
        let Some(file) = input.files().and_then(|f| f.get(0)) else {
            return;
        };
        input.set_value("");
        spawn_local(async move {
            let text = match JsFuture::from(file.text()).await {
                Ok(t) => t.as_string().unwrap_or_default(),
                Err(_) => return flash_error("Could not read that file."),
            };
            import(&kind, &text).await;
        });
    });
}

fn show(m: Html) {
    set_html("app", &m.into_string());
    set_html("flash", "");
    if let Some(main) = by_id("app") {
        main.scroll_into_view();
    }
}

fn flash(m: Html) {
    set_html("flash", &m.into_string());
}

fn flash_error(msg: &str) {
    flash(views::error(msg));
}

fn mark_nav(route: &str) {
    if let Ok(links) = document().query_selector_all("nav a") {
        for i in 0..links.length() {
            if let Some(a) = links
                .item(i)
                .and_then(|n| n.dyn_into::<web_sys::Element>().ok())
            {
                let href = a.get_attribute("href").unwrap_or_default();
                if href == route {
                    let _ = a.set_attribute("aria-current", "page");
                } else {
                    let _ = a.remove_attribute("aria-current");
                }
            }
        }
    }
}

async fn route() {
    let h = hash();
    let path = h.trim_start_matches('#');
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    mark_nav(&format!("#/{}", parts[0]));
    let on_her_page = parts[0] == "mine";
    let hers = her_phone(on_her_page).await;
    show_as(hers);
    let result = match parts.as_slice() {
        // Her phone has one page; the employer's never open on it.
        _ if hers && !on_her_page => mine(None, None).await,
        [""] => home().await,
        ["history"] => history().await,
        ["times"] => times_page().await,
        ["times", day] => workday(day).await,
        ["settings"] => app()
            .profile()
            .await
            .map(|p| {
                maud::html! { (views::settings(&p)) (drive::settings_section()) (cloud::settings_section()) }
            }),
        ["mine"] => mine(None, None).await,
        ["mine", y] => mine(y.parse().ok(), None).await,
        ["mine", y, id] => mine(y.parse().ok(), Some(id)).await,
        ["cloud", "link"] => Ok(cloud::cloud()
            .and_then(|c| c.her_link())
            .unwrap_or_else(|| views::error("Set up the cloud copy in Settings first."))),
        ["backup"] => app()
            .history()
            .await
            .map(|r| views::backup(app().today(), r.len())),
        ["about"] => Ok(views::about(drive::client_id().is_some())),
        ["downloads"] => downloads_page().await,
        ["run", id] => statement(id).await,
        ["edit", id] => edit(id).await,
        ["year"] => year(app().today().year).await,
        ["year", y] => year(y.parse().unwrap_or_else(|_| app().today().year)).await,
        _ => home().await,
    };
    match result {
        Ok(m) => show(m),
        Err(e) => show(views::error(&e.to_string())),
    }
    if run_form().is_some() {
        update_preview().await;
    }
}

async fn downloads_page() -> Result<Html, AppError> {
    let runs = app().history().await?;
    let missing = nanny_app::MissingField::of(&app().profile().await?);
    Ok(views::downloads(&years_with_runs(&runs), &missing))
}

async fn home() -> Result<Html, AppError> {
    let a = app();
    let profile = a.profile().await?;
    if profile.pay.hourly_rate.0 == 0 {
        return Ok(views::needs_settings(cloud::cloud().is_some()));
    }
    let runs = a.history().await?;
    let input = WeekInput {
        pay_date: a.today(),
        ..WeekInput::default()
    };
    let today = a.workday(a.today()).await?;
    let page = maud::html! { (times::today(a.today(), today.as_ref())) (views::run_form(&input, None, &profile)) (views::recent(&runs)) };
    Ok(page)
}

async fn edit(id: &str) -> Result<Html, AppError> {
    let a = app();
    let run = a.get(id).await?;
    let profile = a.profile().await?;
    Ok(views::run_form(&run.input, Some(id), &profile))
}

async fn history() -> Result<Html, AppError> {
    let runs = app().history().await?;
    Ok(views::history(&runs, &years_with_runs(&runs)))
}

async fn times_page() -> Result<Html, AppError> {
    let a = app();
    let start = a.profile().await?.usual_start;
    Ok(times::page(a.today(), &a.workdays().await?, start))
}

/// `#/times/<date>` corrects that day, or adds it; `#/times/new` starts from today's date.
async fn workday(day: &str) -> Result<Html, AppError> {
    let a = app();
    match Date::parse(day) {
        Some(d) => Ok(times::day_form(d, a.workday(d).await?.as_ref())),
        None => Ok(times::day_form(a.today(), None)),
    }
}

/// After "Arrived now" or "Left now": show the new state where the owner tapped.
async fn tapped(result: Result<nanny_domain::Workday, AppError>) {
    refresh_today().await;
    match result {
        Ok(_) => set_html("flash", ""),
        Err(e) => flash_error(&e.to_string()),
    }
}

/// Redraw today's card, leaving a half-typed pay form as it is.
async fn refresh_today() {
    let Some(card) = by_id("today") else { return };
    if run_form().is_none() {
        // The Times page: its table and summary change too, and it has nothing to lose.
        return route().await;
    }
    let a = app();
    if let Ok(day) = a.workday(a.today()).await {
        card.set_outer_html(&times::today(a.today(), day.as_ref()).into_string());
        update_preview().await;
    }
}

async fn save_workday(form: &HtmlFormElement) {
    let Some(f) = forms::Fields::of(form) else {
        return;
    };
    let (day, editing) = match forms::workday(&f) {
        Ok(d) => d,
        Err(msg) => return flash_error(&msg),
    };
    match app().record_workday(day, editing).await {
        Ok(_) => go("#/times"),
        Err(e) => flash_error(&e.to_string()),
    }
}

async fn delete_workday(date: &str) {
    let Some(date) = Date::parse(date) else {
        return;
    };
    if !confirm("Delete this day's times?") {
        return;
    }
    match app().delete_workday(date).await {
        Ok(()) => go("#/times"),
        Err(e) => flash_error(&e.to_string()),
    }
}

async fn share_times() {
    match app().export_times().await {
        Ok(csv) => {
            let name = format!("Arrival times {}.csv", app().today());
            platform::share_or_download(&name, csv.as_bytes(), "text/csv").await;
        }
        Err(e) => flash_error(&e.to_string()),
    }
}

/// Copy the recorded hours, carried by the button, into the pay form.
fn use_times(button: &web_sys::Element) {
    let Some(form) = run_form() else { return };
    for (field, data) in [("hours", "data-hours"), ("daily_overtime", "data-overtime")] {
        let input = form
            .query_selector(&format!("input[name={field}]"))
            .ok()
            .flatten()
            .and_then(|i| i.dyn_into::<HtmlInputElement>().ok());
        if let (Some(i), Some(v)) = (input, button.get_attribute(data)) {
            i.set_value(&v);
        }
    }
    spawn_local(update_preview());
}

async fn statement(id: &str) -> Result<Html, AppError> {
    Ok(views::statement(&app().statement(id).await?))
}

async fn year(y: i32) -> Result<Html, AppError> {
    let a = app();
    let runs = a.history().await?;
    let mut years = years_with_runs(&runs);
    if !years.contains(&y) {
        years.push(y);
        years.sort_unstable_by(|a, b| b.cmp(a));
    }
    Ok(views::year(&a.year_report(y).await?, &years))
}

fn run_form() -> Option<HtmlFormElement> {
    by_id("run-form").and_then(|f| f.dyn_into().ok())
}

async fn update_preview() {
    let Some(form) = run_form() else { return };
    let Some(f) = forms::Fields::of(&form) else {
        return;
    };
    // The hint needs only the dates, so it shows before any hours are entered.
    let hint = match forms::week_dates(&f) {
        Ok(input) => app().worked_time(&input).await.ok(),
        Err(_) => None,
    };
    let hint = hint.map(|t| times::hint(&t).into_string());
    set_html("times-hint", &hint.unwrap_or_default());
    let editing = f.text("id");
    let editing = (!editing.is_empty()).then_some(editing);
    let html = match forms::week(&f) {
        Err(msg) => views::error(&msg),
        Ok(input) => {
            let a = app();
            match (
                a.preview(&input, editing.as_deref()).await,
                a.profile().await,
            ) {
                (Ok(r), Ok(p)) => views::preview(&r, p.pay.hourly_rate),
                (Err(e), _) | (_, Err(e)) => views::error(&e.to_string()),
            }
        }
    };
    set_html("preview", &html.into_string());
}

async fn save_run(form: &HtmlFormElement) {
    let Some(f) = forms::Fields::of(form) else {
        return;
    };
    let id = f.text("id");
    let id = (!id.is_empty()).then_some(id);
    let input = match forms::week(&f) {
        Ok(i) => i,
        Err(msg) => return flash_error(&msg),
    };
    match app().record(input, id).await {
        Ok(run) => {
            go(&format!("#/run/{}", run.id));
        }
        Err(e) => flash_error(&e.to_string()),
    }
}

async fn save_settings(form: &HtmlFormElement) {
    let Some(f) = forms::Fields::of(form) else {
        return;
    };
    match forms::profile(&f) {
        Err(msg) => flash_error(&msg),
        Ok(p) => match app().save_profile(&p).await {
            Ok(()) => {
                go("#/");
                flash(views::notice("Settings saved."));
            }
            Err(e) => flash_error(&e.to_string()),
        },
    }
}

async fn delete(id: &str) {
    if !confirm("Delete this pay week? The rest of the year is recalculated.") {
        return;
    }
    match app().delete(id).await {
        Ok(()) => go("#/history"),
        Err(e) => flash_error(&e.to_string()),
    }
}

async fn export() {
    let a = app();
    match a.export().await {
        Ok(b) => {
            platform::download(
                &format!("nanny-payroll-backup-{}.json", b.exported_on),
                &b.to_json(),
                "application/json",
            );
            flash(views::notice(
                "Backup downloaded. Keep it somewhere safe; it contains pay data.",
            ));
        }
        Err(e) => flash_error(&e.to_string()),
    }
}

async fn import(kind: &str, text: &str) {
    let a = app();
    if kind == "times" {
        match a.import_times(text).await {
            Ok(r) => {
                route().await;
                flash(views::notice(&times::imported(&r)));
            }
            Err(e) => flash_error(&e.to_string()),
        }
        return;
    }
    let result = match kind {
        "backup" => {
            if !confirm(
                "Replace everything in this browser with this backup? Download a backup first if you are unsure.",
            ) {
                return;
            }
            a.import_backup(text).await
        }
        "csv" => a.import_csv(text).await,
        _ => return,
    };
    match result {
        Ok(rep) => {
            route().await;
            let mut msg = format!("Done. {} weeks saved in this browser.", rep.pay_runs);
            if !rep.years_without_tables.is_empty() {
                msg.push_str(&format!(
                    " No tax tables for {:?}; those weeks keep their stored figures.",
                    rep.years_without_tables
                ));
            }
            flash(views::notice(&msg));
        }
        Err(e) => flash_error(&e.to_string()),
    }
}

/// The employee's phone: no payroll set up here and no owner key, but her key, or her page open.
async fn her_phone(on_her_page: bool) -> bool {
    let Some(c) = cloud::cloud() else {
        return false;
    };
    let unset = app()
        .profile()
        .await
        .is_ok_and(|p| p.pay.hourly_rate.0 == 0);
    unset && !c.has_owner_key() && (c.has_her_key() || on_her_page)
}

/// The page's frame: the employer's menu, or none of it for the employee (see `style.css`).
fn show_as(hers: bool) {
    let doc = document();
    doc.set_title(if hers { "Your pay" } else { "Nanny payroll" });
    if let Some(b) = doc.body() {
        let _ = b.set_attribute("data-view", if hers { "hers" } else { "owner" });
    }
}

async fn mine(year: Option<i32>, statement: Option<&str>) -> Result<Html, AppError> {
    match cloud::cloud() {
        Some(c) => c
            .mine(year, statement, app().today())
            .await
            .map_err(AppError::BadFile),
        None => Ok(views::error(
            "This copy of the page has no cloud copy built in.",
        )),
    }
}

async fn cloud_recover(form: &HtmlFormElement) {
    let (Some(c), Some(f)) = (cloud::cloud(), forms::Fields::of(form)) else {
        return;
    };
    match c.recover(&f.text("code")).await {
        Ok(()) => {
            route().await;
            flash(views::notice(
                "Keys restored. To bring the payroll into this browser, use “Restore this browser from the cloud”.",
            ));
        }
        Err(e) => flash_error(&e),
    }
}

async fn cloud_confirm(form: &HtmlFormElement) {
    let (Some(c), Some(f)) = (cloud::cloud(), forms::Fields::of(form)) else {
        return;
    };
    match c.confirm_keys(&f.text("last")).await {
        Ok(()) => go("#/cloud/link"),
        Err(e) => flash_error(&e),
    }
}

async fn cloud_restore() {
    let Some(c) = cloud::cloud() else { return };
    let json = match c.cloud_backup().await {
        Ok(j) => j,
        Err(e) => return flash_error(&e),
    };
    import("backup", &json).await;
}
