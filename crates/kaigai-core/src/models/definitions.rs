use super::coreml::CoreMlDefinition;

pub struct ModelDefinition {
    pub id: &'static str,
    pub label: &'static str,
    pub provider: &'static str,
    /// What sets this model apart, shown to the user while picking a model.
    pub description: &'static str,
    /// Hugging Face repo the GGML weights (and Core ML archive, if any) are
    /// downloaded from.
    pub repo: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
    pub core_ml: Option<CoreMlDefinition>,
    /// Whether this model supports the Whisper `translate` task.
    /// Distilled/turbo models are fine-tuned on transcription only and
    /// silently ignore the translate flag, outputting the source language.
    pub supports_translate: bool,
}

const COREML_TINY: CoreMlDefinition = CoreMlDefinition {
    encoder_id: "tiny",
    size_bytes: 15_037_446,
    sha256: "c88cbd2648e1f5415092bcf5256add463a0f19943e6938f46e8d4ffdebd47739",
};

const COREML_BASE: CoreMlDefinition = CoreMlDefinition {
    encoder_id: "base",
    size_bytes: 37_922_638,
    sha256: "7e6ab77041942572f239b5b602f8aaa1c3ed29d73e3d8f20abea03a773541089",
};

const COREML_SMALL: CoreMlDefinition = CoreMlDefinition {
    encoder_id: "small",
    size_bytes: 163_083_239,
    sha256: "de43fb9fed471e95c19e60ae67575c2bf09e8fb607016da171b06ddad313988b",
};

const COREML_MEDIUM: CoreMlDefinition = CoreMlDefinition {
    encoder_id: "medium",
    size_bytes: 567_829_413,
    sha256: "79b0b8d436d47d3f24dd3afc91f19447dd686a4f37521b2f6d9c30a642133fbd",
};

const COREML_LARGE_V2: CoreMlDefinition = CoreMlDefinition {
    encoder_id: "large-v2",
    size_bytes: 1_174_643_458,
    sha256: "c65d28737f51d09dff3b9da9d26c2ab6f5d82857c9b049ce383d64c2502a5541",
};

const COREML_LARGE_V3: CoreMlDefinition = CoreMlDefinition {
    encoder_id: "large-v3",
    size_bytes: 1_175_711_232,
    sha256: "47837be7594a29429ec08620043390c4d6d467f8bd362df09e9390ace76a55a4",
};

const COREML_LARGE_V3_TURBO: CoreMlDefinition = CoreMlDefinition {
    encoder_id: "large-v3-turbo",
    size_bytes: 1_173_393_014,
    sha256: "84bedfe895bd7b5de6e8e89a0803dfc5addf8c0c5bc4c937451716bf7cf7988a",
};

pub const MODELS: [ModelDefinition; 11] = [
    ModelDefinition {
        id: "tiny",
        label: "Tiny",
        provider: "OpenAI",
        description: "Fastest and lightest. Expect noticeably more mistakes, especially in Japanese — best for quick tests, not daily use.",
        repo: "ggerganov/whisper.cpp",
        size_bytes: 77_691_713,
        sha256: "be07e048e1e599ad46341c8d2a135645097a538221678b7acdd1b1919c6e1b21",
        core_ml: Some(COREML_TINY),
        supports_translate: true,
    },
    ModelDefinition {
        id: "base",
        label: "Base",
        provider: "OpenAI",
        description: "A step up from Tiny in accuracy, still very fast. Fine for casual viewing where occasional mistakes are okay.",
        repo: "ggerganov/whisper.cpp",
        size_bytes: 147_951_465,
        sha256: "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
        core_ml: Some(COREML_BASE),
        supports_translate: true,
    },
    ModelDefinition {
        id: "small",
        label: "Small",
        provider: "OpenAI",
        description: "Fastest full-precision model that stayed usable in the VTuber benchmark. Best when low latency matters more than accuracy.",
        repo: "ggerganov/whisper.cpp",
        size_bytes: 487_601_967,
        sha256: "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
        core_ml: Some(COREML_SMALL),
        supports_translate: true,
    },
    ModelDefinition {
        id: "medium-q5_0",
        label: "Medium (Q5_0)",
        provider: "OpenAI",
        description: "Recommended everyday default. 5-bit quantized Medium: ~65% smaller and lower memory than full Medium while keeping virtually the same translation quality and Neural Engine acceleration.",
        repo: "ggerganov/whisper.cpp",
        size_bytes: 539_212_467,
        sha256: "19fea4b380c3a618ec4723c3eef2eb785ffba0d0538cf43f8f235e7b3b34220f",
        core_ml: Some(COREML_MEDIUM),
        supports_translate: true,
    },
    ModelDefinition {
        id: "medium",
        label: "Medium",
        provider: "OpenAI",
        description: "Full-precision Medium from the VTuber benchmark. More accurate than Small while still comfortably real-time on Apple Silicon with Neural Engine enabled.",
        repo: "ggerganov/whisper.cpp",
        size_bytes: 1_533_763_059,
        sha256: "6c14d5adee5f86394037b4e4e8b59f1673b6cee10e3cf0b11bbdbee79c156208",
        core_ml: Some(COREML_MEDIUM),
        supports_translate: true,
    },
    ModelDefinition {
        id: "large-v2-q5_0",
        label: "Large v2 (Q5_0)",
        provider: "OpenAI",
        description: "5-bit quantized Large v2 (~1.1 GB vs 3.1 GB). Often hallucinates less on Japanese-to-English streams than Large v3 while running at a third of the memory footprint.",
        repo: "ggerganov/whisper.cpp",
        size_bytes: 1_080_732_091,
        sha256: "3a214837221e4530dbc1fe8d734f302af393eb30bd0ed046042ebf4baf70f6f2",
        core_ml: Some(COREML_LARGE_V2),
        supports_translate: true,
    },
    ModelDefinition {
        id: "large-v2",
        label: "Large v2",
        provider: "OpenAI",
        description: "Full-precision Large v2. Strong Japanese-to-English stability with fewer hallucinated repetitions than Large v3 on noisy streams.",
        repo: "ggerganov/whisper.cpp",
        size_bytes: 3_094_623_691,
        sha256: "9a423fe4d40c82774b6af34115b8b935f34152246eb19e80e376071d3f999487",
        core_ml: Some(COREML_LARGE_V2),
        supports_translate: true,
    },
    ModelDefinition {
        id: "large-v3-q5_0",
        label: "Large v3 (Q5_0)",
        provider: "OpenAI",
        description: "5-bit quantized Large v3 (~1.1 GB vs 3.1 GB). Near-identical accuracy to full Large v3 with dramatically faster downloads and lower RAM usage.",
        repo: "ggerganov/whisper.cpp",
        size_bytes: 1_081_140_203,
        sha256: "d75795ecff3f83b5faa89d1900604ad8c780abd5739fae406de19f23ecd98ad1",
        core_ml: Some(COREML_LARGE_V3),
        supports_translate: true,
    },
    ModelDefinition {
        id: "large-v3",
        label: "Large v3",
        provider: "OpenAI",
        description: "Full-precision accuracy-first option. Best on difficult audio, but much heavier than Medium or Q5_0 variants.",
        repo: "ggerganov/whisper.cpp",
        size_bytes: 3_095_033_483,
        sha256: "64d182b440b98d5203c4f9bd541544d84c605196c4f7b845dfa11fb23594d1e2",
        core_ml: Some(COREML_LARGE_V3),
        supports_translate: true,
    },
    ModelDefinition {
        id: "large-v3-turbo-q5_0",
        label: "Large v3 Turbo (Q5_0)",
        provider: "OpenAI",
        description: "5-bit quantized Large v3 Turbo (~574 MB). Ultra-fast Japanese/multilingual transcription. Translation to English is not supported by Turbo models.",
        repo: "ggerganov/whisper.cpp",
        size_bytes: 574_041_195,
        sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
        core_ml: Some(COREML_LARGE_V3_TURBO),
        supports_translate: false,
    },
    ModelDefinition {
        id: "large-v3-turbo",
        label: "Large v3 Turbo",
        provider: "OpenAI",
        description: "Full-precision distilled Large v3: about 6x faster with nearly identical Japanese transcription accuracy. Translation to English is not supported by this model.",
        repo: "ggerganov/whisper.cpp",
        size_bytes: 1_624_555_275,
        sha256: "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69",
        core_ml: Some(COREML_LARGE_V3_TURBO),
        supports_translate: false,
    },
];

/// Look up a built-in Whisper model definition by id.
///
/// # Errors
/// Returns an error if `id` is not in the catalog.
pub fn definition(id: &str) -> Result<&'static ModelDefinition, String> {
    MODELS
        .iter()
        .find(|model| model.id == id)
        .ok_or_else(|| format!("unknown Whisper model: {id}"))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn model_ids_and_hashes_are_unique_and_well_formed() {
        let mut ids = HashSet::new();
        for model in &MODELS {
            assert!(ids.insert(model.id), "duplicate model id: {}", model.id);
            assert_eq!(model.sha256.len(), 64, "bad sha256 len for {}", model.id);
            assert!(
                model.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
                "non-hex sha256 for {}",
                model.id
            );
            assert!(model.size_bytes > 0);
            if let Some(core_ml) = &model.core_ml {
                assert_eq!(core_ml.sha256.len(), 64);
                assert!(core_ml.size_bytes > 0);
            }
        }
    }

    #[test]
    fn quantized_variants_share_base_coreml_encoders() {
        assert_eq!(
            definition("medium-q5_0")
                .expect("medium-q5_0")
                .core_ml
                .expect("coreml")
                .encoder_id,
            "medium"
        );
        assert_eq!(
            definition("large-v2-q5_0")
                .expect("large-v2-q5_0")
                .core_ml
                .expect("coreml")
                .encoder_id,
            "large-v2"
        );
        assert_eq!(
            definition("large-v3-q5_0")
                .expect("large-v3-q5_0")
                .core_ml
                .expect("coreml")
                .encoder_id,
            "large-v3"
        );
        assert_eq!(
            definition("large-v3-turbo-q5_0")
                .expect("large-v3-turbo-q5_0")
                .core_ml
                .expect("coreml")
                .encoder_id,
            "large-v3-turbo"
        );
    }
}
