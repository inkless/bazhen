//! `SHA256SUMS`, the file of a release that says the SHA-256 of each archive, as `sha256sum` writes it:
//! a line for each, the hash in hex, two spaces and the name. It shows a download that broke.

/// The SHA-256 that `sums` says the file `name` has. None where it says none, or two; what else is in
/// it, a later release's say, is passed over.
pub fn sum_of<'a>(sums: &'a [u8], name: &str) -> Option<&'a str> {
    let mut said = std::str::from_utf8(sums)
        .ok()?
        .lines()
        .filter_map(|line| line.split_once("  "))
        .filter(|(_, of)| *of == name)
        .map(|(sum, _)| sum);
    let sum = said.next().filter(|sum| is_sum(sum))?;
    said.next().is_none().then_some(sum)
}

fn is_sum(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAME: &str = "bazhen-0.2.0-aarch64-apple-darwin.tar.gz";

    #[test]
    fn finds_the_sum_of_the_file_by_its_whole_name() {
        let (own, other) = ("0a".repeat(32), "1b".repeat(32));
        let sums = format!("{other}  {NAME}.sig\n# more, later\n{own}  {NAME}\n{other}  x{NAME}\n");
        assert_eq!(sum_of(sums.as_bytes(), NAME), Some(own.as_str()));
        assert_eq!(sum_of(sums.as_bytes(), "bazhen"), None);
    }

    #[test]
    fn takes_no_sum_that_is_said_twice_or_isnt_one() {
        let sum = "0a".repeat(32);
        for sums in [
            format!("{sum}  {NAME}\n{sum}  {NAME}\n"),
            format!("{}  {NAME}\n", sum.to_uppercase()),
            format!("{sum}0  {NAME}\n"),
            format!("{}  {NAME}\n", "0a".repeat(31)),
            format!("{sum} {NAME}\n"),
            format!("  {NAME}\n"),
            String::new(),
        ] {
            assert_eq!(sum_of(sums.as_bytes(), NAME), None, "{sums:?}");
        }
        let cut = [format!("{sum}  {NAME}\n").as_bytes(), b"\xff"].concat();
        assert_eq!(sum_of(&cut, NAME), None);
    }
}
