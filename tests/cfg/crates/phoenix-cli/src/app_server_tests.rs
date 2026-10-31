// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cli\src\app_server.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_contracts_name_every_dispatched_method() {
        let contract = contracts();
        let names = contract["methods"]
            .as_array()
            .unwrap()
            .iter()
            .map(|method| method["method"].as_str().unwrap())
            .collect::<Vec<_>>();
        for expected in [
            "initialize",
            "newConversation",
            "sendUserTurn",
            "thread/read",
            "thread/loadedList",
            "subscribe",
            "unsubscribe",
            "dynamicTool/register",
            "interrupt",
        ] {
            assert!(names.contains(&expected), "missing contract for {expected}");
        }
        let aliases = contract["methods"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|method| {
                method["aliases"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
            })
            .collect::<Vec<_>>();
        for expected in ["readConversation", "listConversations", "thread/subscribe"] {
            assert!(aliases.contains(&expected), "missing alias {expected}");
        }
        assert_eq!(contract["notifications"][0]["method"], "turnCompleted");
