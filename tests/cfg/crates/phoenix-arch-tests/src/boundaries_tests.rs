// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-arch-tests\src\boundaries.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_matrix_parses_from_toml() {
        let matrix = parse_matrix(
            "[crates.phoenix-core]\ndepends_on = []\n\n[crates.phoenix-agent]\ndepends_on = [\"phoenix-core\"]\n",
            "test",
        )
        .unwrap();
        assert_eq!(matrix.crates.len(), 2);
        assert!(matrix.crates["phoenix-agent"].contains("phoenix-core"));
    }

    #[test]
    fn an_undeclared_edge_is_a_violation() {
        let matrix = parse_matrix(
            "[crates.phoenix-core]\ndepends_on = []\n\n[crates.phoenix-agent]\ndepends_on = [\"phoenix-core\"]\n",
            "test",
        )
        .unwrap();
        let mut edges = BTreeMap::new();
        edges.insert(
            "phoenix-agent".to_string(),
            BTreeSet::from(["phoenix-core".to_string(), "phoenix-api".to_string()]),
        );
        let found = violations(&matrix, &edges);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].dependency, "phoenix-api");
    }

    #[test]
    fn a_declared_edge_is_not_a_violation() {
        let matrix = parse_matrix(
            "[crates.phoenix-core]\ndepends_on = []\n\n[crates.phoenix-agent]\ndepends_on = [\"phoenix-core\"]\n",
            "test",
        )
        .unwrap();
        let mut edges = BTreeMap::new();
        edges.insert(
            "phoenix-agent".to_string(),
            BTreeSet::from(["phoenix-core".to_string()]),
        );
        assert!(violations(&matrix, &edges).is_empty());
    }
