//! What is wrong with a field, in words: the messages of `validationMessage` and of the bubble at
//! a field that keeps its form from being sent. They are the ones Chrome has.

use crate::dates;
use crate::dom::{Dom, NodeId};
use crate::forms::{self, *};

/// What is wrong with a control; empty if nothing is, or if it is not looked at.
pub fn message(dom: &Dom, n: NodeId) -> String {
    let (Some(flags), Some(e)) = (forms::validity(dom, n).filter(|f| *f != 0), dom.element(n)) else { return String::new() };
    let has = |f: u32| flags & f != 0;
    if has(CUSTOM_ERROR) {
        return dom.custom_errors.get(&n).cloned().unwrap_or_default();
    }
    let kind = if e.tag == "input" { forms::input_type(e) } else { e.tag.clone() };
    let many = e.attr("multiple").is_some();
    let v = forms::value(dom, n);
    if has(BAD_INPUT) {
        return if kind == "number" { "Please enter a number." } else { "Please enter a valid value. The field is incomplete or has an invalid date." }.into();
    }
    if has(VALUE_MISSING) {
        return match kind.as_str() {
            "checkbox" => "Please check this box if you want to proceed.",
            "radio" => "Please select one of these options.",
            "select" => "Please select an item in the list.",
            "file" if many => "Please select one or more files.",
            "file" => "Please select a file.",
            _ => "Please fill out this field.",
        }.into();
    }
    if has(TYPE_MISMATCH) {
        if kind == "url" {
            return "Please enter a URL.".into();
        }
        let all: Vec<&str> = if many { v.split(',').collect() } else { vec![&v] };
        return all.into_iter().find(|a| !forms::valid_email(a)).map_or(String::new(), email);
    }
    if has(PATTERN_MISMATCH) {
        return "Please match the requested format.".into();
    }
    if has(TOO_LONG | TOO_SHORT) {
        let plural = |n: usize| format!("{n} character{}", if n == 1 { "" } else { "s" });
        let (how, end, limit) = if has(TOO_LONG) { ("shorten", "less", "maxlength") } else { ("lengthen", "more", "minlength") };
        let limit = e.attr(limit).and_then(|m| m.trim().parse().ok()).unwrap_or(0);
        return format!("Please {how} this text to {} or {end} (you are currently using {}).", plural(limit), plural(v.encode_utf16().count()));
    }
    let date = dates::is_date(&kind);
    let said = |x: f64| if date { dates::written(&kind, &dates::text(&kind, x)) } else { forms::format_number(x) };
    let (min, max) = (dates::limit(e, "min"), dates::limit(e, "max"));
    if has(RANGE_UNDERFLOW | RANGE_OVERFLOW) {
        return match (min, max) {
            (Some(a), Some(b)) if a > b && kind == "time" => format!("Value must be between {} and {}.", said(a), said(b)),
            (Some(a), Some(b)) if a > b => format!("Minimum value ({}) must be less than the maximum value ({}).", said(a), said(b)),
            (Some(a), Some(b)) if a == b => format!("Value must be {}.", said(a)),
            (Some(a), _) if has(RANGE_UNDERFLOW) => if date { format!("Value must be {} or later.", said(a)) } else { format!("Value must be greater than or equal to {}.", said(a)) },
            (_, b) => if date { format!("Value must be {} or earlier.", said(b.unwrap_or(0.0))) } else { format!("Value must be less than or equal to {}.", said(b.unwrap_or(0.0))) },
        };
    }
    // What is left is a value between two steps.
    let (Some(step), Some(x)) = (dates::step(e), dates::number(&kind, &v)) else { return String::new() };
    let base = dates::step_base(e);
    let tidy = |x: f64| if date { x } else { format!("{x:.12e}").parse().unwrap_or(x) };
    let below = tidy(base + ((x - base) / step).floor() * step);
    let near: Vec<String> = [below, tidy(below + step)].into_iter().filter(|x| min.is_none_or(|m| *x >= m) && max.is_none_or(|m| *x <= m)).map(said).collect();
    match &near[..] {
        [a, b] if a != b => format!("Please enter a valid value. The two nearest valid values are {a} and {b}."),
        [a, ..] => format!("Please enter a valid value. The nearest valid value is {a}."),
        [] => "Please enter a valid value.".into(),
    }
}

/// What keeps a text from being an address for mail.
fn email(a: &str) -> String {
    let a = a.trim();
    if a.is_empty() {
        return "Please enter a non-empty email address.".into();
    }
    let Some((name, domain)) = a.split_once('@') else { return format!("Please include an '@' in the email address. '{a}' is missing an '@'.") };
    if name.is_empty() {
        return format!("Please enter a part followed by '@'. '{a}' is incomplete.");
    }
    if domain.is_empty() {
        return format!("Please enter a part following '@'. '{a}' is incomplete.");
    }
    if let Some(c) = name.chars().find(|c| !(c.is_ascii_alphanumeric() || ".!#$%&'*+/=?^_`{|}~-".contains(*c))) {
        return format!("A part followed by '@' should not contain the symbol '{c}'.");
    }
    if let Some(c) = domain.chars().find(|c| !(c.is_ascii_alphanumeric() || ".-".contains(*c))) {
        return format!("A part following '@' should not contain the symbol '{c}'.");
    }
    if domain.starts_with('.') || domain.ends_with('.') || domain.contains("..") {
        return format!("'.' is used at a wrong position in '{domain}'.");
    }
    "Please enter an email address.".into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_mistake_is_named_as_in_chrome() {
        let email = |v: &str, attrs: &str| (format!("type=email {attrs} value=\"{v}\""), v.to_string());
        let cases = [
            ("required".to_string(), "Please fill out this field."),
            ("type=checkbox required".into(), "Please check this box if you want to proceed."),
            ("type=radio name=r required".into(), "Please select one of these options."),
            ("type=file required".into(), "Please select a file."),
            ("type=file required multiple".into(), "Please select one or more files."),
            (email("abc", "").0, "Please include an '@' in the email address. 'abc' is missing an '@'."),
            (email("abc@", "").0, "Please enter a part following '@'. 'abc@' is incomplete."),
            (email("@b", "").0, "Please enter a part followed by '@'. '@b' is incomplete."),
            (email("a b@c", "").0, "A part followed by '@' should not contain the symbol ' '."),
            (email("a@b c", "").0, "A part following '@' should not contain the symbol ' '."),
            (email("a@b..c", "").0, "'.' is used at a wrong position in 'b..c'."),
            (email("a@-b", "").0, "Please enter an email address."),
            (email("a@b,", "multiple").0, "Please enter a non-empty email address."),
            ("type=url value=x".into(), "Please enter a URL."),
            ("pattern=a value=b title=T".into(), "Please match the requested format."),
            ("type=number min=5 value=1.50".into(), "Value must be greater than or equal to 5."),
            ("type=number max=5 value=6".into(), "Value must be less than or equal to 5."),
            ("type=number min=5 max=5 value=6".into(), "Value must be 5."),
            ("type=number min=9 max=5 value=6".into(), "Minimum value (9) must be less than the maximum value (5)."),
            ("type=number min=1 max=10 value=1.5".into(), "Please enter a valid value. The two nearest valid values are 1 and 2."),
            ("type=number min=0 step=0.1 value=0.35".into(), "Please enter a valid value. The two nearest valid values are 0.3 and 0.4."),
            ("type=number min=1 max=10 step=9 value=5".into(), "Please enter a valid value. The two nearest valid values are 1 and 10."),
            ("type=number min=0 max=10 step=7 value=9".into(), "Please enter a valid value. The nearest valid value is 7."),
            ("type=date min=2024-01-10 value=2024-01-09".into(), "Value must be 01/10/2024 or later."),
            ("type=date max=2024-01-10 value=2024-01-11".into(), "Value must be 01/10/2024 or earlier."),
            ("type=date min=2024-01-01 step=7 value=2024-01-03".into(), "Please enter a valid value. The two nearest valid values are 01/01/2024 and 01/08/2024."),
            ("type=time min=09:00 value=08:00".into(), "Value must be 9:00 AM or later."),
            ("type=time min=10:00 max=09:00 value=09:30".into(), "Value must be between 10:00 AM and 9:00 AM."),
            ("type=month min=2024-05 value=2024-04".into(), "Value must be May 2024 or later."),
            ("type=week min=2024-W05 value=2024-W04".into(), "Value must be Week 05, 2024 or later."),
            ("value=fine".into(), ""),
            ("type=time min=22:00 max=06:00 value=23:00".into(), ""),
        ];
        for (attrs, says) in cases {
            let dom = crate::html::parse(&format!("<input {attrs}>"));
            let n = dom.descendants(Dom::ROOT).into_iter().find(|&n| dom.tag(n) == "input").unwrap();
            assert_eq!(message(&dom, n), says, "{attrs}");
        }
    }

    #[test]
    fn what_was_typed_may_be_too_long_too_short_or_no_value_at_all() {
        let typed = |html: &str, v: &str| {
            let mut dom = crate::html::parse(html);
            let n = dom.descendants(Dom::ROOT).into_iter().find(|&n| matches!(dom.tag(n), "input" | "textarea")).unwrap();
            dom.values.insert(n, v.into());
            let before = message(&dom, n);
            dom.typed.insert(n);
            (before, message(&dom, n))
        };
        assert_eq!(typed("<input minlength=3>", "a"), (String::new(), "Please lengthen this text to 3 characters or more (you are currently using 1 character).".into()));
        assert_eq!(typed("<textarea maxlength=3></textarea>", "abcde"), (String::new(), "Please shorten this text to 3 characters or less (you are currently using 5 characters).".into()));
        assert_eq!(typed("<input type=number minlength=9>", "1e").1, "Please enter a number.");
        let mut dom = crate::html::parse("<input type=date required><select required><option value=''>-</select><input id=c>");
        let find = |dom: &Dom, tag: &str| dom.descendants(Dom::ROOT).into_iter().filter(|&n| dom.tag(n) == tag).collect::<Vec<_>>();
        let (date, last, list) = (find(&dom, "input")[0], find(&dom, "input")[1], find(&dom, "select")[0]);
        assert_eq!((message(&dom, date).as_str(), message(&dom, list).as_str()), ("Please fill out this field.", "Please select an item in the list."));
        let mut half = dates::Parts::default();
        half.set(dates::Part::Day, Some(3));
        dom.parts.insert(date, half);
        assert_eq!(message(&dom, date), "Please enter a valid value. The field is incomplete or has an invalid date.");
        dom.untyped(date);
        assert_eq!(message(&dom, date), "Please fill out this field.");
        dom.custom_errors.insert(last, "No.".into());
        assert_eq!(message(&dom, last), "No.");
    }
}
