//! The structure-aware splitter (MEDULLA-INGEST-WORKER-R920.2, R920.6).

use std::path::PathBuf;
use std::time::Instant;

use medulla_document::fragment::{BlockKind, CaptionTarget, Fragment};
use medulla_document::processing::ChunkSpan;
use medulla_document::structured::{
    fragments_of_markdown, readdress, split_structured, ChunkKind, ContextRole, StructuredChunk,
    StructuredChunking, CHUNK_UNIT_TOO_LARGE,
};
use medulla_method_contract::contract::Digest256;
use medulla_modality::artifact::ModalityKind;

fn fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/readers")
        .join(name);
    String::from_utf8(std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())))
        .expect("utf-8 fixture")
}

fn fragment(text: &str, block: BlockKind, heading: &[&str]) -> Fragment {
    let span = ChunkSpan {
        ordinal: 0,
        heading_path: heading.iter().map(|h| (*h).to_string()).collect(),
        start_byte: 0,
        end_byte: text.len(),
        start_char: 0,
        end_char: text.chars().count(),
    };
    Fragment::new(
        Digest256::sha256(text.as_bytes()),
        span,
        text.to_string(),
        ModalityKind::Document,
    )
    .and_then(|f| f.with_block(block))
    .expect("fragment")
}

/// Fragments of a Markdown body, as `normalize_record` builds them from a `body`.
fn markdown_fragments(text: &str) -> Vec<Fragment> {
    fragments_of_markdown(Digest256::sha256(text.as_bytes()), text).expect("fragments")
}

fn kinds(chunks: &[StructuredChunk]) -> Vec<ChunkKind> {
    chunks.iter().map(|c| c.kind).collect()
}

// spec: MEDULLA-INGEST-WORKER-R920.2
#[test]
fn no_cut_inside_rows_or_items_and_context_attaches() {
    let text = fixture("structured.md");
    let fragments = markdown_fragments(&text);
    let chunks = split_structured(&text, &fragments, &StructuredChunking::default()).unwrap();

    let tables: Vec<&StructuredChunk> = chunks
        .iter()
        .filter(|c| matches!(c.kind, ChunkKind::Table { .. }))
        .collect();
    assert_eq!(tables.len(), 3, "{:?}", kinds(&chunks));
    for (index, chunk) in tables.iter().enumerate() {
        assert_eq!(chunk.fragments.len(), 40);
        assert_eq!(
            chunk.kind,
            ChunkKind::Table {
                table: 1,
                first_row: 1 + 40 * index as u32,
                last_row: 40 + 40 * index as u32
            }
        );
        let header: Vec<&str> = chunk
            .context
            .iter()
            .filter(|c| c.role == ContextRole::TableHeader)
            .map(|c| c.text.as_str())
            .collect();
        assert_eq!(header, ["| region | quarter | amount |"]);
        let captions: Vec<&str> = chunk
            .context
            .iter()
            .filter(|c| c.role == ContextRole::Caption)
            .map(|c| c.text.as_str())
            .collect();
        assert_eq!(captions, ["Table 1: Quarterly totals"]);
    }
    assert_eq!(
        chunks.iter().filter(|c| c.kind == ChunkKind::List).count(),
        1
    );
    let figure = chunks
        .iter()
        .find(|c| matches!(c.kind, ChunkKind::Figure { .. }))
        .expect("figure chunk");
    assert_eq!(figure.context.len(), 1);
    assert_eq!(figure.context[0].text, "Figure 1: Growth");
    assert!(chunks.iter().all(|c| c.span.heading_path == ["Results"]));

    // No boundary falls inside a row or an item: each such fragment lies inside one chunk.
    for fragment in &fragments {
        if matches!(
            fragment.block,
            BlockKind::TableRow { header: false, .. } | BlockKind::ListItem { .. }
        ) {
            let owners = chunks
                .iter()
                .filter(|c| {
                    c.span.start_byte <= fragment.span.start_byte
                        && fragment.span.end_byte <= c.span.end_byte
                })
                .count();
            assert_eq!(owners, 1, "fragment {}", fragment.span.ordinal);
        }
    }
    // Ordinals are dense from 0 in source order.
    for (index, chunk) in chunks.iter().enumerate() {
        assert_eq!(chunk.span.ordinal as usize, index);
    }

    // A deeper item stays with the item before it when the group fits.
    let items = [("a", 0u8), ("a1", 1), ("a2", 1), ("b", 0), ("b1", 1)].map(|(t, depth)| {
        fragment(
            t,
            BlockKind::ListItem {
                depth,
                ordinal: None,
            },
            &[],
        )
    });
    let (joined, items) = readdress(&items);
    let tight = StructuredChunking {
        max_bytes: 256,
        min_bytes: 16,
        overlap_bytes: 16,
        table_rows_max: 40,
        hard_max_bytes: 1024,
    };
    let one = split_structured(&joined, &items, &tight).unwrap();
    assert_eq!(one.len(), 1);

    // Only a paragraph over the window is cut inside, and its cuts overlap.
    let long = "Alpha beta gamma delta. ".repeat(40);
    let para = [fragment(long.trim(), BlockKind::Paragraph, &[])];
    let (joined, para) = readdress(&para);
    let cut = split_structured(&joined, &para, &tight).unwrap();
    assert!(cut.len() > 1);
    assert!(cut
        .iter()
        .all(|c| c.span.end_byte - c.span.start_byte <= 256));
    assert!(cut[1].span.start_byte < cut[0].span.end_byte);

    // A caption whose target is absent stays running text.
    let lone = [fragment(
        "Table 9: Nothing",
        BlockKind::Caption {
            target: CaptionTarget::Table(9),
        },
        &[],
    )];
    let (joined, lone) = readdress(&lone);
    let kept = split_structured(&joined, &lone, &tight).unwrap();
    assert_eq!(kinds(&kept), [ChunkKind::Prose]);

    // A row over the window and under the hard limit stays whole and is flagged;
    // a row over the hard limit refuses the document and names the block.
    let wide = "x".repeat(300);
    let rows = [
        fragment(
            "h1\th2",
            BlockKind::TableRow {
                table: 1,
                row: 0,
                header: true,
            },
            &[],
        ),
        fragment(
            &wide,
            BlockKind::TableRow {
                table: 1,
                row: 1,
                header: false,
            },
            &[],
        ),
    ];
    let (joined, rows) = readdress(&rows);
    let whole = split_structured(&joined, &rows, &tight).unwrap();
    assert_eq!(whole.len(), 1);
    assert!(whole[0].oversize);
    assert_eq!(whole[0].context[0].text, "h1\th2");
    let giant = StructuredChunking {
        hard_max_bytes: 256,
        ..tight
    };
    let refusal = split_structured(&joined, &rows, &giant).unwrap_err();
    assert_eq!(refusal.code, CHUNK_UNIT_TOO_LARGE);
}

// spec: MEDULLA-INGEST-WORKER-R920.6
#[test]
fn every_chunk_and_context_span_reextracts() {
    let source = fixture("structured.md");
    let (text, fragments) = readdress(&markdown_fragments(&source));
    let chunks = split_structured(&text, &fragments, &StructuredChunking::default()).unwrap();
    assert!(!chunks.is_empty());
    for chunk in &chunks {
        let slice = &text[chunk.span.start_byte..chunk.span.end_byte];
        let joined: Vec<&str> = chunk
            .fragments
            .iter()
            .map(|i| fragments[*i as usize].text.as_str())
            .collect();
        assert_eq!(slice, joined.join("\n"), "chunk {}", chunk.span.ordinal);
        assert_eq!(
            slice.chars().count(),
            chunk.span.end_char - chunk.span.start_char
        );
        for context in &chunk.context {
            assert_eq!(
                &text[context.span.start_byte..context.span.end_byte],
                context.text
            );
        }
    }
}

// spec: MEDULLA-INGEST-WORKER-R920.2
#[test]
fn split_scales_linearly() {
    let mixed = |count: usize| -> (String, Vec<Fragment>) {
        let mut fragments = Vec::with_capacity(count);
        let mut table_row = 0u32;
        for i in 0..count {
            let block = match i % 10 {
                0 => BlockKind::Heading { level: 1 },
                1..=3 => BlockKind::Paragraph,
                4..=6 => BlockKind::ListItem {
                    depth: 0,
                    ordinal: None,
                },
                _ => {
                    table_row += 1;
                    BlockKind::TableRow {
                        table: (i / 1000) as u32 + 1,
                        row: table_row,
                        header: false,
                    }
                }
            };
            fragments.push(fragment(
                &format!("block {i} with some text to carry"),
                block,
                &[],
            ));
        }
        readdress(&fragments)
    };
    let mut runs = Vec::new();
    for count in [10usize, 1_000, 100_000] {
        let (text, fragments) = mixed(count);
        let started = Instant::now();
        let chunks = split_structured(&text, &fragments, &StructuredChunking::default()).unwrap();
        runs.push((text.len(), started.elapsed()));
        assert!(!chunks.is_empty());
    }
    let (mid_bytes, mid) = runs[1];
    let (big_bytes, big) = runs[2];
    let allowed = mid.as_secs_f64() * (big_bytes as f64 / mid_bytes as f64) * 8.0 + 0.05;
    assert!(
        big.as_secs_f64() <= allowed,
        "{big:?} for {big_bytes} bytes vs {mid:?} for {mid_bytes}"
    );
}
