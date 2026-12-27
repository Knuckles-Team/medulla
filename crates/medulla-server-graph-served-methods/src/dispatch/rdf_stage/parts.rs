//! The triples of a sealed stage split by subject (MEDULLA-FEDERATED-QUERY-R747.6).
//!
//! A row of the new graph needs every triple of its subject, and these can lie in any chunk. The
//! commit therefore first sorts the staged batches into parts by the subject, each a file, and
//! then builds the rows of one part at a time: only one part is in memory. A resource a triple
//! only names is a node too, so its id is noted in the part it belongs to.
//!
//! Each part is a range of ids, so the parts one after another are in the order of the store and
//! the transaction writes its rows from one end of the tables to the other.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::{BufRead, BufReader, BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use medulla_kernel::lock_recovery::LockRecovery;
use medulla_rdf::mapping::{subject_id, term_node_id};
use medulla_rdf::oxrdf::Triple;
use medulla_server_mutation::mutation_batch::create_private;

use super::read_batch;

/// Bytes of canonical triples one part aims at. All triples of one subject are in one part. The rows
/// of four parts are built at a time, and one part takes about 20 times its bytes while they are.
const PART_BYTES: u64 = 8 * 1024 * 1024;
/// Parts at most: each has a file open while the stage is split.
const MAX_PARTS: u64 = 256;
/// Lines of the stage that are read to find where the parts begin.
const SAMPLED_LINES: u64 = 8_192;

/// The parts of one stage. Their files are removed when this is dropped.
pub struct StageParts {
    files: Vec<PathBuf>,
    /// The first id of each part but the first, in order.
    starts: Vec<String>,
    /// Whether an id names a node, for the few ids the rules ask about.
    named: Mutex<HashMap<String, bool>>,
}

/// One part, read back.
#[derive(Default)]
pub struct Part {
    pub triples: Vec<Triple>,
    /// Rows of this part that a triple of any part names.
    pub named: BTreeSet<String>,
}

impl StageParts {
    /// Split `batches` into files under `directory`, and remove each batch when its triples are
    /// in the parts, so the stage never holds its bytes twice.
    pub fn split(directory: &Path, batches: &[PathBuf], bytes: u64) -> Result<Self, String> {
        Self::split_into(
            directory,
            batches,
            bytes.div_ceil(PART_BYTES).clamp(1, MAX_PARTS) as usize,
        )
    }

    fn split_into(directory: &Path, batches: &[PathBuf], count: usize) -> Result<Self, String> {
        let parts = Self {
            files: (0..count)
                .map(|index| directory.join(format!("part-{index:04}")))
                .collect(),
            starts: starts_of(batches, count)?,
            named: Mutex::new(HashMap::new()),
        };
        let mut writers = Vec::with_capacity(count);
        for file in &parts.files {
            writers.push(BufWriter::new(create_private(file).map_err(text)?));
        }
        for batch in batches {
            parts.sort_batch(&mut writers, &read_batch(batch)?)?;
            std::fs::remove_file(batch).map_err(text)?;
        }
        for writer in &mut writers {
            writer.flush().map_err(text)?;
        }
        Ok(parts)
    }

    fn sort_batch(
        &self,
        writers: &mut [BufWriter<std::fs::File>],
        triples: &[Triple],
    ) -> Result<(), String> {
        let mut noted = HashSet::new();
        for triple in triples {
            let at = self.part_of(&subject_id(&triple.subject));
            let line = medulla_rdf::mapping::to_ntriples(std::slice::from_ref(triple))?;
            writers[at].write_all(line.as_bytes()).map_err(text)?;
            let Some(object) = term_node_id(&triple.object) else {
                continue;
            };
            let at = self.part_of(&object);
            if noted.contains(&object) {
                continue;
            }
            // A line of a triple never starts with a quotation mark.
            let line = serde_json::to_string(&object).map_err(text)?;
            writeln!(writers[at], "{line}").map_err(text)?;
            noted.insert(object);
        }
        Ok(())
    }

    /// The part the row `id` belongs to.
    pub fn part_of(&self, id: &str) -> usize {
        self.starts.partition_point(|start| start.as_str() <= id)
    }

    /// How many parts there are.
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Read one part, in the order its triples were sent.
    pub fn read(&self, part: usize) -> Result<Part, String> {
        let mut read = Part::default();
        let mut document = String::new();
        let file = std::fs::File::open(&self.files[part]).map_err(text)?;
        for line in BufReader::new(file).lines() {
            let line = line.map_err(text)?;
            if line.starts_with('"') {
                read.named
                    .insert(serde_json::from_str(&line).map_err(text)?);
            } else {
                document.push_str(&line);
                document.push('\n');
            }
        }
        read.triples = medulla_rdf::mapping::parse_ntriples(&document)?;
        Ok(read)
    }

    /// Bytes the files of the parts hold.
    pub fn bytes(&self) -> u64 {
        let size = |file: &PathBuf| file.metadata().map_or(0, |held| held.len());
        self.files.iter().map(size).sum()
    }

    /// Whether the stage names the node `id`. A part that does not read holds nothing, so a rule
    /// that asks for a row refuses.
    pub fn names(&self, id: &str) -> bool {
        let mut named = self.named.lock_recovering("rdf stage named ids");
        if let Some(there) = named.get(id) {
            return *there;
        }
        let there = self.read(self.part_of(id)).is_ok_and(|part| {
            let subject = |triple: &Triple| subject_id(&triple.subject) == id;
            part.named.contains(id) || part.triples.iter().any(subject)
        });
        named.insert(id.to_string(), there);
        there
    }
}

impl Drop for StageParts {
    fn drop(&mut self) {
        for file in &self.files {
            let _ = std::fs::remove_file(file);
        }
    }
}

/// Where `count` parts of about the same size begin, from lines spread evenly over `batches`. Too
/// few different ids give fewer parts, and the files of the others stay empty.
fn starts_of(batches: &[PathBuf], count: usize) -> Result<Vec<String>, String> {
    let sizes: Vec<u64> = batches
        .iter()
        .map(|batch| batch.metadata().map(|held| held.len()).map_err(text))
        .collect::<Result<_, _>>()?;
    let step = (sizes.iter().sum::<u64>() / SAMPLED_LINES).max(1) as usize;
    let mut ids = Vec::new();
    for (batch, size) in batches.iter().zip(sizes) {
        let mut file = BufReader::new(std::fs::File::open(batch).map_err(text)?);
        for at in (0..size).step_by(step) {
            file.seek(SeekFrom::Start(at)).map_err(text)?;
            let mut line = String::new();
            if at > 0 {
                // The place is inside a line, perhaps inside a character.
                file.skip_until(b'\n').map_err(text)?;
            }
            file.read_line(&mut line).map_err(text)?;
            for triple in medulla_rdf::mapping::parse_ntriples(&line)? {
                ids.extend(term_node_id(&triple.object));
                ids.push(subject_id(&triple.subject));
            }
        }
    }
    ids.sort_unstable();
    let mut starts: Vec<String> = (1..count)
        .filter_map(|part| ids.get(ids.len() * part / count).cloned())
        .collect();
    starts.dedup();
    Ok(starts)
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// The stage `document`, sent in batches of `lines` lines and split into `count` parts.
    pub fn split(name: &str, document: &str, lines: usize, count: usize) -> (PathBuf, StageParts) {
        let directory =
            std::env::temp_dir().join(format!("medulla-parts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let all: Vec<&str> = document.lines().collect();
        let batches: Vec<PathBuf> = all
            .chunks(lines)
            .enumerate()
            .map(|(index, lines)| {
                let path = directory.join(format!("batch-{index}"));
                std::fs::write(&path, lines.join("\n") + "\n").unwrap();
                path
            })
            .collect();
        let parts = StageParts::split_into(&directory, &batches, count).unwrap();
        assert!(batches.iter().all(|batch| !batch.exists()));
        (directory, parts)
    }

    // spec: MEDULLA-FEDERATED-QUERY-R747.6
    #[test]
    fn every_triple_is_in_the_part_of_its_subject_and_every_object_is_noted() {
        let document = "<http://x/a> <http://x/p> \"1\" .\n\
                        <http://x/a> <http://x/q> <http://x/b> .\n\
                        _:n <http://x/q> <http://x/a> .\n\
                        <http://x/b> <http://x/q> _:n .\n\
                        <http://x/a> <http://x/p> \"2\" .\n";
        let (directory, parts) = split("sorted", document, 2, 7);
        let mut triples = 0;
        for part in 0..parts.len() {
            let read = parts.read(part).unwrap();
            triples += read.triples.len();
            for triple in &read.triples {
                assert_eq!(parts.part_of(&subject_id(&triple.subject)), part);
            }
            assert!(read.named.iter().all(|id| parts.part_of(id) == part));
        }
        assert_eq!(triples, 5);
        for id in ["<http://x/a>", "<http://x/b>", "_:n"] {
            assert!(parts.names(id), "{id}");
        }
        assert!(!parts.names("<http://x/c>"));
        assert!(parts.bytes() > 0);
        drop(parts);
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 0);
        std::fs::remove_dir_all(directory).unwrap();
    }
}
