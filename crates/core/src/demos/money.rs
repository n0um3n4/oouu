/// Parse a fixed two-place decimal into checked minor units.
pub(super) fn cents(value: &str) -> Option<i64> {
    let (whole, fraction) = value.split_once('.')?;
    let digits = whole.strip_prefix('-').unwrap_or(whole);
    if digits.is_empty()
        || !digits.bytes().all(|digit| digit.is_ascii_digit())
        || fraction.len() != 2
        || !fraction.bytes().all(|digit| digit.is_ascii_digit())
    {
        return None;
    }
    let magnitude = digits
        .parse::<i128>()
        .ok()?
        .checked_mul(100)?
        .checked_add(fraction.parse::<i128>().ok()?)?;
    let signed = if whole.starts_with('-') {
        -magnitude
    } else {
        magnitude
    };
    i64::try_from(signed).ok()
}
