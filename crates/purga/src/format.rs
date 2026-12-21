//! How sizes, counts and outcomes read on a terminal.

use purga_core::apply::{ItemOutcome, Outcome, Refusal};

const SIZE_UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];

/// `1 item`, `2 items`.
pub fn count(number: usize, noun: &str) -> String {
    if number == 1 {
        return format!("1 {noun}");
    }

    format!("{number} {noun}s")
}

/// The known sizes added up in binary units, `at least` when one is unknown.
pub fn total_size(sizes: &[Option<u64>]) -> String {
    if !sizes.is_empty() && sizes.iter().all(Option::is_none) {
        return String::from("size unknown");
    }

    let known: u64 = sizes.iter().flatten().sum();
    let formatted = format_size(known);

    if sizes.iter().any(Option::is_none) {
        return format!("at least {formatted}");
    }

    formatted
}

pub fn format_size(bytes: u64) -> String {
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < SIZE_UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }

    let name = SIZE_UNITS.get(unit).copied().unwrap_or("B");
    if unit == 0 {
        return format!("{bytes} {name}");
    }

    format!("{value:.1} {name}")
}

/// One line per applied item: what happened, the key, the action and the
/// size or the reason.
pub fn outcome_line(item: &ItemOutcome) -> String {
    let key = format!("{}/{}", item.entity_id, item.target_id);
    let subject = format!("{} {}", item.action.verb(), item.action.subject());

    match &item.outcome {
        Outcome::Cleaned { size_bytes } => {
            format!("cleaned  {key}  {subject}  {}", total_size(&[*size_bytes]))
        }
        Outcome::Trashed { size_bytes } => {
            format!("trashed  {key}  {subject}  {}", total_size(&[*size_bytes]))
        }
        Outcome::Planned => format!("would  {key}  {subject}"),
        Outcome::Refused { refusal } => format!("refused  {key}  {subject}: {refusal}"),
        Outcome::Failed { message } => format!("failed  {key}  {subject}: {message}"),
    }
}

/// Whether the item failed, or was refused for a reason other than `--trash`.
pub fn is_problem(item: &ItemOutcome) -> bool {
    match &item.outcome {
        Outcome::Refused { refusal } => *refusal != Refusal::CannotTrash,
        Outcome::Failed { .. } => true,
        Outcome::Cleaned { .. } | Outcome::Trashed { .. } | Outcome::Planned => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{format_size, total_size};

    #[test]
    fn formats_bytes_without_a_fraction() {
        assert_eq!(format_size(1023), "1023 B");
    }

    #[test]
    fn formats_binary_units() {
        assert_eq!(format_size(1536), "1.5 KiB");
        assert_eq!(format_size(3 * 1024 * 1024 * 1024), "3.0 GiB");
    }

    #[test]
    fn an_unknown_size_makes_the_total_a_floor() {
        assert_eq!(total_size(&[Some(2048), None]), "at least 2.0 KiB");
    }

    #[test]
    fn no_known_size_says_so() {
        assert_eq!(total_size(&[None]), "size unknown");
    }

    #[test]
    fn nothing_adds_up_to_zero() {
        assert_eq!(total_size(&[]), "0 B");
    }
}
