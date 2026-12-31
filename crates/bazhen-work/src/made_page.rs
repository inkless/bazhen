//! The pages of the notebook that plugins make: each page `config.toml` gives a confirmed plugin with
//! `[page]`, whose script prints the whole of it. A page is made when a paired device asks for one that
//! is due, and once as its plugin is confirmed, if there is none yet. Two pages that lead to one file
//! are one page, which the first plugin by name makes. A run that fails leaves the page from before.

mod asking;
mod place;

use std::collections::BTreeSet;
use std::path::PathBuf;

pub use asking::{AskMadePageRequest, MadePage, MadePageRun, MadePageRunEnd};
pub(crate) use asking::{ask, show};
use bazhen_daemon::layer::{Asked, ConfirmedPart, Folders, HookError, Outcome, Wanted, WorkCore};
use bazhen_protocol::plugins::PAGE_MAX_BYTES;
use futures_util::StreamExt as _;
use futures_util::stream::FuturesUnordered;
pub(crate) use place::leads_to;
use place::{Way, named};
use serde::Serialize;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::store::projects::{Named, all};

/// The part that makes a page.
pub(crate) const PAGE: &str = "page";

/// A page that a confirmed plugin makes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Page {
    /// The run that makes it, of its path in the notebook.
    wanted: Wanted,
    /// Its project's name.
    project: String,
    at: PathBuf,
}

/// Each page that `parts`, those of the confirmed plugins by name, make in `projects`: of two that lead
/// to one file the first alone, also where only capitals tell them apart, as a disk may take those for
/// the same. One that leads elsewhere than it did when it was confirmed is left out.
fn pages(projects: &[Named], parts: &[ConfirmedPart]) -> Vec<Page> {
    let mut taken = BTreeSet::new();
    let of = |part: &ConfirmedPart| {
        let led = part.pages.iter().filter_map(|page| {
            let (project, at) = named(projects, &page.page).ok()?;
            let of = at.display().to_string();
            (of == page.leads_to).then(|| (project.name.clone(), at, of))
        });
        led.collect::<Vec<_>>()
    };
    let mut pages = Vec::new();
    for part in parts {
        for (project, at, of) in of(part) {
            if taken.insert(of.to_lowercase()) {
                let wanted = Wanted {
                    plugin: part.plugin.clone(),
                    fingerprint: part.fingerprint.clone(),
                    part: PAGE,
                    of,
                };
                pages.push(Page {
                    wanted,
                    project,
                    at,
                });
            }
        }
    }
    pages
}

/// Every page that is made now.
async fn made_now(core: &WorkCore) -> Result<Vec<Page>, HookError> {
    let parts = core.confirmed_plugins(PAGE).await?;
    let projects = core.read(all).await??;
    Ok(pages(&projects, &parts))
}

/// The page that `wanted` makes, if it is still to: its plugin is confirmed as it was, and no other is
/// before it.
async fn still(core: &WorkCore, wanted: &Wanted) -> Result<Option<Page>, String> {
    let pages = made_now(core).await.map_err(|err| err.to_string())?;
    Ok(pages.into_iter().find(|page| page.wanted == *wanted))
}

/// What `job` answers of `page`, given the notebook's folders, run where it may read and write files.
async fn on_disk<T: Send + 'static>(
    folders: Folders,
    page: &Page,
    job: impl FnOnce(Way) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let at = page.at.clone();
    let ran = tokio::task::spawn_blocking(move || job(Way::to(&folders, &at)?)).await;
    ran.map_err(|err| err.to_string())?
}

/// What a page's script is given on its stdin, as one line of JSON.
#[derive(Serialize)]
struct Given<'a> {
    /// The project's name.
    project: &'a str,
    /// The whole path of the file on the disk.
    page: &'a str,
}

/// What the script that makes `wanted` is given; none where nobody wants it any more, as a first page once
/// a file is there.
async fn begin(core: &WorkCore, wanted: &Wanted) -> Result<Option<String>, String> {
    let Some(page) = still(core, wanted).await? else {
        return Ok(None);
    };
    let is_first = core.stands(wanted).is_first;
    let whole = on_disk(core.folders(), &page, move |way| {
        way.has_folder()?;
        if is_first && way.made()?.is_some() {
            return Ok(None);
        }
        let whole = way.whole().into_os_string().into_string();
        whole
            .map(Some)
            .map_err(|_| "its path isn't UTF-8".to_owned())
    });
    let Some(whole) = whole.await? else {
        return Ok(None);
    };
    let given = Given {
        project: &page.project,
        page: &whole,
    };
    let line = serde_json::to_string(&given).map_err(|err| err.to_string())?;
    Ok(Some(line + "\n"))
}

/// The most of a page that is kept of what its script prints.
fn most() -> usize {
    usize::try_from(PAGE_MAX_BYTES).unwrap_or(usize::MAX)
}

/// Puts what the script that makes `wanted` printed in the page's place. False where nobody wants it
/// any more, or it is a first page and a file came meanwhile.
async fn take(core: &WorkCore, wanted: &Wanted, ran: &Outcome) -> Result<bool, String> {
    if ran.cut {
        let most = PAGE_MAX_BYTES >> 20;
        return Err(format!(
            "it printed more than {most} MiB, the most a page may have"
        ));
    }
    if !ran.is_text {
        return Err("what it printed isn't UTF-8".to_owned());
    }
    if ran.stdout.trim().is_empty() {
        return Err("it printed no page".to_owned());
    }
    let Some(page) = still(core, wanted).await? else {
        return Ok(false);
    };
    let (html, is_first) = (ran.stdout.clone(), core.stands(wanted).is_first);
    let put = on_disk(core.folders(), &page, move |way| {
        let is_to = !is_first || way.made()?.is_none();
        if is_to {
            way.put(&html)?;
        }
        Ok(is_to)
    });
    put.await
}

/// Asks for each page of the plugin `name`, just confirmed, that isn't there yet.
async fn first(core: &WorkCore, name: &str) {
    let pages = match made_now(core).await {
        Ok(pages) => pages,
        Err(err) => {
            tracing::warn!("bazhen: the pages of the plugin {name} weren't made: {err}");
            return;
        }
    };
    for page in pages.iter().filter(|page| page.wanted.plugin == name) {
        let made = on_disk(core.folders(), page, |way| way.made());
        // One whose way or file can't be used is asked for too: that run says why.
        if !matches!(made.await, Ok(Some(_))) {
            core.ask_first(&page.wanted);
        }
    }
}

/// Makes the pages asked for beside the daemon, until `stop`, which ends the runs under way.
pub(crate) fn start(core: WorkCore, stop: CancellationToken, tracker: &TaskTracker) {
    tracker.spawn(async move { stop.run_until_cancelled(make(&core)).await });
}

/// Does what is asked for as it comes: a plugin's own pages one after the other, by its turn, and each
/// plugin's beside the others'.
async fn make(core: &WorkCore) {
    let mut under_way = FuturesUnordered::new();
    loop {
        tokio::select! {
            Some(()) = under_way.next() => {}
            asked = core.next_asked() => under_way.push(async move {
                match asked {
                    Asked::Confirmed(name) => first(core, &name).await,
                    Asked::Run(wanted) => {
                        let begin = async || begin(core, &wanted).await;
                        let take = async |ran: &Outcome| take(core, &wanted, ran).await;
                        core.run_asked(&wanted, most(), begin, take).await;
                    }
                }
            }),
        }
    }
}

#[cfg(test)]
mod tests;
