pub(crate) fn partial_response_text(
    option_halt_answer: Option<&str>,
    accumulated_text: &str,
) -> String {
    match option_halt_answer {
        Some(answer) => answer.to_string(),
        None => accumulated_text.to_string(),
    }
}
