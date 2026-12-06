use phoenix_scheduler_cron::cron::CronSchedule;

/// Display classification of one cron field, derived from the canonical
/// engine's value set (R3.3): `Any` is a full-range field, `Step(n)` is a
/// full-span `*/n` progression, `Value(v)` is a single value, and `Other`
/// is anything the humanizer does not narrate (ranges and lists stay raw).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CronField {
    Any,
    Step(u32),
    Value(u32),
    Other,
}

fn classify_field(values: &[u32], min: u32, max: u32) -> CronField {
    if values.is_empty() {
        return CronField::Other;
    }
    let full: Vec<u32> = (min..=max).collect();
    if values == full {
        return CronField::Any;
    }
    if values.len() == 1 {
        return CronField::Value(values[0]);
    }
    if values[0] == min {
        if let Some(step) = values.windows(2).next().map(|pair| pair[1] - pair[0]) {
            let progression: Vec<u32> =
                full.iter().step_by(step.max(1) as usize).copied().collect();
            if step > 1 && values == progression.as_slice() {
                return CronField::Step(step);
            }
        }
    }
    CronField::Other
}

fn cron_day_name(value: u32) -> Option<&'static str> {
    Some(match value {
        0 | 7 => "Sunday",
        1 => "Monday",
        2 => "Tuesday",
        3 => "Wednesday",
        4 => "Thursday",
        5 => "Friday",
        6 => "Saturday",
        _ => return None,
    })
}

/// Shift numeric day-of-week tokens from the stored legacy numbering
/// (0 = Sunday … 6 = Saturday, with 7 also Sunday) into the canonical
/// numbering (1 = Sunday … 7 = Saturday) before handing the expression to
/// `CronSchedule`, so displayed weekday names keep their current meaning.
fn translate_legacy_weekday_field(field: &str) -> String {
    fn shift(token: &str) -> String {
        match token.trim().parse::<u32>() {
            Ok(7) => "1".to_string(),
            Ok(value) => (value + 1).to_string(),
            Err(_) => token.to_string(),
        }
    }
    field
        .split(',')
        .map(|item| {
            let (base, step) = match item.split_once('/') {
                Some((base, step)) => (base, Some(step)),
                None => (item, None),
            };
            let translated = if base == "*" || base == "?" {
                base.to_string()
            } else if let Some((from, to)) = base.split_once('-') {
                format!("{}-{}", shift(from), shift(to))
            } else {
                shift(base)
            };
            match step {
                Some(step) => format!("{translated}/{step}"),
                None => translated,
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

#[must_use]
pub fn human_schedule(expression: &str) -> String {
    let trimmed = expression.trim();
    match trimmed {
        "@hourly" => return "hourly".to_string(),
        "@daily" | "@midnight" => return "daily".to_string(),
        "@weekly" => return "weekly".to_string(),
        "@monthly" => return "monthly".to_string(),
        "@yearly" | "@annually" => return "yearly".to_string(),
        _ => {}
    }
    let fields: Vec<&str> = trimmed.split_whitespace().collect();
    if fields.len() != 5 {
        return trimmed.to_string();
    }
    // R3.3: validation and field sets come from the canonical engine; the
    // local surface-syntax classifier is gone.
    let translated = format!(
        "{} {} {} {} {}",
        fields[0],
        fields[1],
        fields[2],
        fields[3],
        translate_legacy_weekday_field(fields[4])
    );
    let Ok(schedule) = CronSchedule::parse(&translated, "UTC") else {
        return trimmed.to_string();
    };
    let minute = classify_field(&schedule.minutes(), 0, 59);
    let hour = classify_field(&schedule.hours(), 0, 23);
    let dom = classify_field(&schedule.days_of_month(), 1, 31);
    let month = classify_field(&schedule.months(), 1, 12);
    let dow_values: Vec<u32> = schedule
        .days_of_week()
        .iter()
        .map(|value| value - 1)
        .collect();
    let dow = classify_field(&dow_values, 0, 6);
    if month != CronField::Any {
        return trimmed.to_string();
    }
    let at = |h: u32, m: u32| format!("{h:02}:{m:02}");
    if dom == CronField::Any && dow == CronField::Any {
        return match (hour, minute) {
            (CronField::Any, CronField::Any | CronField::Step(1)) => "every minute".to_string(),
            (CronField::Any, CronField::Step(n)) => format!("every {n} minutes"),
            (CronField::Step(1) | CronField::Any, CronField::Value(0)) => "hourly".to_string(),
            (CronField::Step(n), CronField::Value(0)) => format!("every {n} hours"),
            (CronField::Any, CronField::Value(m)) => format!("hourly at :{m:02}"),
            (CronField::Value(h), CronField::Value(m)) => format!("daily {}", at(h, m)),
            _ => trimmed.to_string(),
        };
    }
    if dom == CronField::Any {
        if let (CronField::Value(d), CronField::Value(h), CronField::Value(m)) = (dow, hour, minute)
        {
            if let Some(day) = cron_day_name(d) {
                return format!("{day}s {}", at(h, m));
            }
        }
        return trimmed.to_string();
    }
    if dow == CronField::Any {
        if let (CronField::Value(1), CronField::Value(h), CronField::Value(m)) = (dom, hour, minute)
        {
            return format!("monthly {}", at(h, m));
        }
    }
    trimmed.to_string()
}
