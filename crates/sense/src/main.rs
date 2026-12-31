//! Lit des textes sur l'entrée standard, écrit leurs vecteurs sur la sortie standard, jusqu'à
//! ce que Volt ferme le tube. Lancé sans réseau ni accès aux fichiers de l'utilisateur.
#![forbid(unsafe_code)]

use rten::{Model, NodeId};
use rten_tensor::NdTensor;
use rten_tensor::prelude::*;
use sha2::{Digest, Sha256};
use std::error::Error;
use std::io::{BufWriter, stdin, stdout};
use std::path::Path;
use std::process::ExitCode;
use tokenizers::{EncodeOptions, Tokenizer};
use volt_core::sense::{Hello, read_texts, write_hello, write_vectors};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Le modèle en accepte plus, mais un passage de Volt en compte environ 250.
const MAX_TOKENS: usize = 512;

fn main() -> ExitCode {
    // Un message d'erreur n'irait nulle part : Volt voit seulement que le processus s'arrête.
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::from(1),
    }
}

fn run() -> Result<()> {
    let exe = std::env::current_exe()?;
    let folder = exe.parent().ok_or("dossier inconnu")?;
    let (engine, hello) = Engine::load(folder)?;
    let mut input = stdin().lock();
    let mut out = BufWriter::new(stdout().lock());
    write_hello(&mut out, hello)?;
    while let Some(texts) = read_texts(&mut input)? {
        let vectors: Result<Vec<_>> = texts.iter().map(|text| engine.embed(text)).collect();
        write_vectors(&mut out, &vectors?)?;
    }
    Ok(())
}

struct Engine {
    model: Model,
    tokenizer: Tokenizer,
    ids: NodeId,
    mask: NodeId,
    output: NodeId,
}

impl Engine {
    fn load(folder: &Path) -> Result<(Self, Hello)> {
        let bytes = std::fs::read(folder.join("model.onnx"))?;
        let hash = Sha256::digest(&bytes).into();
        let model = Model::load(bytes)?;
        let engine = Self {
            ids: model.node_id("input_ids")?,
            mask: model.node_id("attention_mask")?,
            output: *model.output_ids().first().ok_or("modèle sans sortie")?,
            tokenizer: tokenizers::from_file(folder.join("tokenizer.json"))
                .map_err(|e| e.to_string())?,
            model,
        };
        let dimension = engine.embed("Volt")?.len();
        let hello = Hello {
            model: hash,
            dimension,
        };
        Ok((engine, hello))
    }

    /// Le premier jeton, ajouté par le modèle, résume tout le texte.
    fn embed(&self, text: &str) -> Result<Vec<f32>> {
        let encoded = self
            .tokenizer
            .encode(text, &EncodeOptions::default())
            .wait()
            .map_err(|e| e.to_string())?;
        let all = encoded.first().ok_or("texte non découpé")?.ids();
        let mut ids: Vec<i32> = all.iter().take(MAX_TOKENS).map(|id| *id as i32).collect();
        // Un texte coupé garde son jeton de fin.
        if let (Some(end), Some(last)) = (all.last(), ids.last_mut()) {
            *last = *end as i32;
        }
        let shape = [1, ids.len()];
        let mask = NdTensor::from_data(shape, vec![1i32; ids.len()]);
        let ids = NdTensor::from_data(shape, ids);
        let inputs = vec![(self.ids, ids.into()), (self.mask, mask.into())];
        let [out] = self.model.run_n(inputs, [self.output], None)?;
        let out: NdTensor<f32, 3> = out.try_into()?;
        Ok(out.slice((0, 0)).iter().copied().collect())
    }
}
