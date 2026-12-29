#![no_main]

use std::time::Duration;

use bazhen_page_marks::{LONGEST, MOST_ELEMENTS, Most, marks};
use libfuzzer_sys::fuzz_target;

// Any page at all, as an agent could write it: the reader never panics, which would end the daemon,
// and what it gives is bounded whatever the page says: no more marks than were asked for, each of
// them bounded too, and so all of them together.
const MOST: Most = Most {
    decisions: 30,
    options: 6,
};

fuzz_target!(|html: &str| {
    if let Ok(found) = marks(html, Duration::from_secs(5), MOST) {
        assert!(found.many + found.strays <= MOST_ELEMENTS);
        assert!(found.decisions.len() == found.many.min(MOST.decisions));
        let mut bytes = 0;
        for one in &found.decisions {
            assert!(one.options.len() == one.offers.min(MOST.options));
            bytes += one.question.len() + one.options.iter().map(String::len).sum::<usize>();
        }
        assert!(bytes <= MOST.decisions * (1 + MOST.options) * LONGEST);
    }
});
