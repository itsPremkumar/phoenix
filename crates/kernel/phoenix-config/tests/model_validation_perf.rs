use std::time::Instant;

use phoenix_config::{Config, ModelConfig, ProviderConfig};

#[test]
fn model_validation_scales_with_a_large_catalog() -> Result<(), Box<dyn std::error::Error>> {
    const MODEL_COUNT: usize = 9_049;
    const SAMPLES: usize = 15;

    let mut config = Config::default();
    // Validation requires a configured store, but this pure-logic benchmark
    // does not connect to it or open an embedded database.
    config.database.surreal.endpoint = Some("ws://127.0.0.1:8000".to_owned());
    config.providers.push(ProviderConfig {
        id: "bench-provider".to_owned(),
        ..ProviderConfig::default()
    });
    config.models = (0..MODEL_COUNT)
        .map(|index| ModelConfig {
            id: format!("model-{index:05}"),
            provider: "bench-provider".to_owned(),
            aliases: vec![format!("alias-{index:05}")],
            ..ModelConfig::default()
        })
        .collect();

    let mut samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let started = Instant::now();
        let errors = config.validate();
        samples.push(started.elapsed().as_micros());
        assert!(
            errors.is_empty(),
            "large catalog failed validation: {errors:?}"
        );
    }
    samples.sort_unstable();
    let min = samples.first().copied().ok_or("no validation samples")?;
    let median = samples
        .get(SAMPLES / 2)
        .copied()
        .ok_or("median validation sample is missing")?;
    let max = samples.last().copied().ok_or("no validation samples")?;
    let samples_us = samples
        .iter()
        .map(|sample| sample.to_string())
        .collect::<Vec<_>>()
        .join(",");

    let report_path = std::env::temp_dir().join(format!(
        "phoenix-model-validation-{}.txt",
        std::process::id()
    ));
    std::fs::write(
        report_path,
        format!(
            "models={MODEL_COUNT}\nsamples={SAMPLES}\nmin_us={}\nmedian_us={}\nmax_us={}\nsamples_us={samples_us}\n",
            min, median, max,
        ),
    )?;
    Ok(())
}
