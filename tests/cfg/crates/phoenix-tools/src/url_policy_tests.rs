// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\url_policy.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn private_hosts_are_recognised_in_every_spelling() {
        for host in [
            "localhost",
            "app.localhost",
            "printer.lan",
            "wiki.internal",
            "nas.local",
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.1",
            "172.16.0.1",
            "172.31.255.255",
            "169.254.7.7",
            "100.64.0.1",
            "100.127.255.255",
            "0.0.0.0",
            "::1",
            "[::1]",
            "fd00::1",
            "fc84:1234::1",
        ] {
            assert!(host_is_private(host), "{host} should be private");
        }
        for host in [
            "example.com",
            "api.openai.com",
            "8.8.8.8",
            "172.32.0.1",
            "100.128.0.1",
            "2001:db8::1",
            "[2001:db8::1]:8443",
        ] {
            assert!(!host_is_private(host), "{host} should be public");
        }
