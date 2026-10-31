// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-observability\src\otlp.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_payload_is_otlp_shaped_and_bounded() {
        let exporter = Exporter::new("http://127.0.0.1:4318/v1/metrics");
        let records: Vec<ExportRecord> = (0..5)
            .map(|index| {
                ExportRecord::new("phoenix.runs", index as f64)
                    .with_attribute("run", format!("run_{index}"))
            })
            .collect();
        let payload = exporter.payload(&records);
        let metrics = payload["resourceMetrics"][0]["scopeMetrics"][0]["metrics"]
            .as_array()
            .unwrap();
        assert_eq!(metrics.len(), 5);
        assert_eq!(metrics[0]["name"], "phoenix.runs");
        assert_eq!(
            metrics[0]["sum"]["dataPoints"][0]["attributes"][0]["key"],
            "run"
        );
