use atelier::shared::clock::local_time;

#[test]
fn the_date_is_told_only_for_another_day() {
    const YEAR: u64 = 365 * 86_400;
    let now = 1_700_000_000;
    let today = local_time(now, now);
    assert_eq!(today.len(), "22:13".len(), "{today}");
    let earlier = local_time(now - YEAR, now);
    assert!(earlier.starts_with("2022-11-1"), "{earlier}");
    assert!(earlier.ends_with(&format!(" {today}")), "{earlier}");
}
