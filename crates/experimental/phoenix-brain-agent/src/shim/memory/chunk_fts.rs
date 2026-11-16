use crate::brain_sections::Section;
use crate::section_rank::Ranked;

pub fn best_chunk(body: &str, query: &str) -> Option<(usize, String)> {
    if body.trim().is_empty() {
        return None;
    }

    let chunks = super::embedding::chunks_for(body);
    if chunks.len() <= 1 {
        return None;
    }

    let sections: Vec<Section> = chunks
        .iter()
        .map(|c| Section {
            heading: String::new(),
            body: c.text.clone(),
        })
        .collect();

    let ranked = Ranked::from_sections(sections);
    let matches = ranked.find_relevant(query, 1, usize::MAX, 0.0);
    let best = matches.sections.first()?;

    let pos = chunks
        .iter()
        .find(|c| c.text == best.body)
        .map(|c| c.pos)
        .unwrap_or(0);

    Some((pos, best.body.clone()))
}
