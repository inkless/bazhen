use bazhen_protocol::ids::TaskId;
use bazhen_protocol::tasks::Link;

use super::*;

const MINUTE: Duration = Duration::from_mins(1);

/// The links to `https://<site>/<n>`, each with its number.
fn links(of: &[(&str, u8)]) -> Vec<Asked> {
    let link = |&(site, n): &(&str, u8)| Asked {
        task: TaskId::mint(1, [0; 16]),
        link: Link {
            id: LinkId::mint(1, [n; 16]),
            address: format!("https://{site}/{n}"),
            name: None,
            labels: Vec::new(),
            not_read_since: None,
        },
        said_at: 1,
        read_ms: None,
    };
    of.iter().map(link).collect()
}

/// A plugin that wants the links of `site` every hour.
fn hourly(site: &str) -> LinksPlugin {
    let table = format!("every_minutes = 60\npatterns = [\"https://{site}/*\"]");
    LinksPlugin {
        name: site.to_owned(),
        fingerprint: "f".to_owned(),
        links: Links::of(&table.parse().unwrap()).unwrap(),
    }
}

/// The addresses that begin to be read at each of `minutes`, after `began`; each run ends at once and
/// fails, with no answer for the links that `is_dead` says.
fn read(
    of: &[(&str, u8)],
    plugins: &[LinksPlugin],
    minutes: &[u32],
    is_dead: impl Fn(&str) -> bool,
) -> Vec<(u32, Vec<String>)> {
    let (mut readings, began) = (Readings::default(), Instant::now());
    let mut read = Vec::new();
    for &minute in minutes {
        let now = began + MINUTE * minute;
        for turn in readings.begin(links(of), plugins, now).0 {
            let failed = turn.links.iter().filter(|a| is_dead(&a.link.address));
            let left = Left {
                failed: failed.map(|asked| asked.link.id.clone()).collect(),
                not_given: Vec::new(),
            };
            readings.end(&turn.reader, turn.every, now, left);
            let addresses = turn.links.into_iter().map(|asked| asked.link.address);
            read.push((minute, addresses.collect()));
        }
    }
    read
}

#[test]
fn one_link_that_cant_be_read_is_tried_again_alone_and_the_others_wait_for_the_interval() {
    let of = [("a", 1), ("a", 2), ("a", 3)];
    let minutes: Vec<u32> = (0..=60).collect();
    let read = read(&of, &[hourly("a")], &minutes, |address| {
        address == "https://a/2"
    });
    let all = ["https://a/1", "https://a/2", "https://a/3"].map(str::to_owned);
    let mut expected = vec![(0, all.to_vec())];
    expected.extend((1..12).map(|n| (n * 5, vec![all[1].clone()])));
    expected.push((60, all.to_vec()));
    assert_eq!(read, expected);
}

#[test]
fn an_interval_counts_from_the_last_reading_of_all_not_from_that_of_a_new_link() {
    let (mut readings, began) = (Readings::default(), Instant::now());
    let mut at = |minute: u32, of: &[(&str, u8)]| {
        let now = began + MINUTE * minute;
        let (due, _) = readings.begin(links(of), &[hourly("a")], now);
        for turn in &due {
            readings.end(&turn.reader, turn.every, now, Left::default());
        }
        due.iter().map(|turn| turn.links.len()).sum::<usize>()
    };
    assert_eq!(at(0, &[("a", 1)]), 1);
    assert_eq!(at(50, &[("a", 1), ("a", 2)]), 1);
    assert_eq!(at(59, &[("a", 1), ("a", 2)]), 0);
    assert_eq!(at(60, &[("a", 1), ("a", 2)]), 2);
}
