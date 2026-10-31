// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-web\src\http.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_public_https_url_is_allowed() {
        assert!(guard::check_url("https://example.com/page").is_ok());
    }

    #[test]
    fn a_private_address_is_refused() {
        for url in [
            "http://127.0.0.1/admin",
            "http://localhost:8080/",
            "http://192.168.1.1/",
            "http://10.0.0.1/",
            "http://169.254.169.254/latest/meta-data/",
            "http://[::1]/",
            "http://172.16.0.1/",
        ] {
            assert!(guard::check_url(url).is_err(), "{url} must be refused");
        }
