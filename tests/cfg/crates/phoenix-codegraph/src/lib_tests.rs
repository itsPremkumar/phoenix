// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-codegraph\src\lib.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_language_of_a_path_is_recognised() {
        assert_eq!(Language::of("src/main.rs"), Some(Language::Rust));
        assert_eq!(Language::of("a/b/c.py"), Some(Language::Python));
        assert_eq!(Language::of("x.tsx"), Some(Language::TypeScript));
        assert_eq!(Language::of("x.go"), Some(Language::Go));
        assert_eq!(Language::of("x.txt"), None);
        assert_eq!(Language::of("noextension"), None);
    }

    #[test]
    fn rust_functions_and_types_are_found() {
        let source = r#"
/// A documented function.
pub fn greet(name: &str) -> String {
    format!("hello {name}")
}

pub struct Config {
    pub port: u16,
}

pub enum Mode { Fast, Slow }

pub trait Runner { fn run(&self); }
"#;
        let graph = extract("main.rs", source).expect("extracted");
        let names: Vec<&str> = graph.symbols.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&"greet"));
        assert!(names.contains(&"Config"));
        assert!(names.contains(&"Mode"));
        assert!(names.contains(&"Runner"));
        let greet = graph.symbols.iter().find(|s| s.name == "greet").unwrap();
        assert!(greet.doc.as_deref().unwrap_or("").contains("documented"));
