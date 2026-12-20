use mora::Phone;
use mora::english::{SYLLABLE_RULE, WEIGHT_RULE};
use mora::meter::{Beat, Foot, Mode, beats, scan_best};
use mora::sonance::{is_perfect_rhyme, is_slant_rhyme};
use mora::syllable::syllabify;
use sceno::{
    Footprint, InstanceId, ProjectedItem, Rect, Representation, RoutedRelation, Scene, Size2,
    SourceRef, Transform2, Vec2,
};

const LINE_REPRESENTATION: &str = "knot.rosette.line";
const STANZA_REPRESENTATION: &str = "knot.rosette.stanza";
const PERFECT_RHYME: &str = "mora.perfect-rhyme";
const SLANT_RHYME: &str = "mora.slant-rhyme";

pub trait PronunciationLexicon {
    fn pronunciations(&self, token: &str) -> Option<&[Vec<Phone>]>;
}

impl PronunciationLexicon for mora_cmudict::Cmudict {
    fn pronunciations(&self, token: &str) -> Option<&[Vec<Phone>]> {
        self.pronunciations(token)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CmudictPronunciations;

impl PronunciationLexicon for CmudictPronunciations {
    fn pronunciations(&self, token: &str) -> Option<&[Vec<Phone>]> {
        mora_cmudict::Cmudict::embedded().pronunciations(token)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RosetteConfig {
    pub radius: f32,
    pub stanza_radius: f32,
    pub line_footprint: Size2,
    pub stanza_footprint: Size2,
    pub start_angle_radians: f32,
    pub perfect_rhyme: bool,
    pub slant_rhyme: bool,
    pub meter: bool,
}

impl Default for RosetteConfig {
    fn default() -> Self {
        Self {
            radius: 220.0,
            stanza_radius: 112.0,
            line_footprint: Size2::new(176.0, 48.0),
            stanza_footprint: Size2::new(72.0, 28.0),
            start_angle_radians: -std::f32::consts::FRAC_PI_2,
            perfect_rhyme: true,
            slant_rhyme: true,
            meter: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnresolvedToken {
    pub line: u32,
    pub byte_start: usize,
    pub byte_end: usize,
    pub token: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LexiconCoverage {
    pub total_tokens: usize,
    pub resolved_tokens: usize,
    pub unresolved: Vec<UnresolvedToken>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RosetteProjection {
    pub scene: Scene,
    pub coverage: LexiconCoverage,
    pub interiors: Vec<RosetteInterior>,
    pub meter: Vec<LineMeter>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LineMeter {
    pub line: u32,
    pub beats: Vec<MetricalBeat>,
    pub foot: MetricalFoot,
    pub feet: usize,
    pub fit: f32,
    pub overrun: isize,
    pub regular: bool,
    pub resolved_tokens: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetricalBeat {
    Weak,
    Strong,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetricalFoot {
    Iamb,
    Trochee,
    Dactyl,
    Anapest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RosetteInteriorKind {
    Line,
    Stanza,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RosetteInterior {
    pub instance: InstanceId,
    pub kind: RosetteInteriorKind,
    pub ordinal: u32,
    pub byte_start: usize,
    pub byte_end: usize,
}

pub fn project_rosette(
    document: SourceRef,
    text: &str,
    lexicon: &impl PronunciationLexicon,
    config: RosetteConfig,
) -> RosetteProjection {
    let (lines, stanzas) = parse_document(text);
    let mut scene = Scene::new();
    scene.generation = generation(&document, text);
    let mut coverage = LexiconCoverage::default();
    let mut interiors = Vec::new();
    let mut meter = Vec::new();

    if lines.is_empty() {
        return RosetteProjection {
            scene,
            coverage,
            interiors,
            meter,
        };
    }

    let positions: Vec<Vec2> = (0..lines.len())
        .map(|index| {
            let angle = config.start_angle_radians
                + std::f32::consts::TAU * index as f32 / lines.len() as f32;
            Vec2::new(config.radius * angle.cos(), config.radius * angle.sin())
        })
        .collect();

    for (index, line) in lines.iter().enumerate() {
        let source = scene.intern_source(interior_source(&document, "line", line.start, line.end));
        let instance = InstanceId(scene.items.len() as u32);
        scene.items.push(ProjectedItem {
            source,
            space: Scene::WORLD,
            transform: Transform2::translation(positions[index].x, positions[index].y),
            footprint: Footprint::Rect {
                size: config.line_footprint,
            },
            representation: Representation::Open {
                kind: LINE_REPRESENTATION.into(),
            },
            layer: 1,
            visible: true,
            hit: None,
            channels: Vec::new(),
        });
        interiors.push(RosetteInterior {
            instance,
            kind: RosetteInteriorKind::Line,
            ordinal: index as u32,
            byte_start: line.start,
            byte_end: line.end,
        });

        for token in &line.tokens {
            coverage.total_tokens += 1;
            if lexicon
                .pronunciations(&token.normalized)
                .is_some_and(|p| !p.is_empty())
            {
                coverage.resolved_tokens += 1;
            } else {
                coverage.unresolved.push(UnresolvedToken {
                    line: index as u32,
                    byte_start: token.start,
                    byte_end: token.end,
                    token: token.text.clone(),
                });
            }
        }
    }

    for (index, stanza) in stanzas.iter().enumerate() {
        let position = stanza_position(stanza, &positions, config.stanza_radius);
        let source = scene.intern_source(interior_source(
            &document,
            "stanza",
            stanza.start,
            stanza.end,
        ));
        let instance = InstanceId(scene.items.len() as u32);
        scene.items.push(ProjectedItem {
            source,
            space: Scene::WORLD,
            transform: Transform2::translation(position.x, position.y),
            footprint: Footprint::Rect {
                size: config.stanza_footprint,
            },
            representation: Representation::Open {
                kind: STANZA_REPRESENTATION.into(),
            },
            layer: 0,
            visible: true,
            hit: None,
            channels: Vec::new(),
        });
        interiors.push(RosetteInterior {
            instance,
            kind: RosetteInteriorKind::Stanza,
            ordinal: index as u32,
            byte_start: stanza.start,
            byte_end: stanza.end,
        });
    }

    if config.meter {
        for (index, line) in lines.iter().enumerate() {
            if let Some(scansion) = scan_line(index as u32, line, lexicon) {
                meter.push(scansion);
            }
        }
    }

    for left in 0..lines.len() {
        let Some(left_word) = lines[left].tokens.last() else {
            continue;
        };
        let Some(left_pronunciations) = lexicon.pronunciations(&left_word.normalized) else {
            continue;
        };

        for right in (left + 1)..lines.len() {
            let Some(right_word) = lines[right].tokens.last() else {
                continue;
            };
            let Some(right_pronunciations) = lexicon.pronunciations(&right_word.normalized) else {
                continue;
            };
            let relation = pronunciations_rhyme(left_pronunciations, right_pronunciations);
            let kind = match relation {
                Some(RhymeKind::Perfect) if config.perfect_rhyme => Some((PERFECT_RHYME, 1.0)),
                Some(RhymeKind::Slant) if config.slant_rhyme => Some((SLANT_RHYME, 0.6)),
                _ => None,
            };
            if let Some((kind, weight)) = kind {
                scene.relations.push(RoutedRelation {
                    form: Default::default(),
                    from: InstanceId(left as u32),
                    to: InstanceId(right as u32),
                    space: Scene::WORLD,
                    points: vec![positions[left], positions[right]],
                    kind: Some(kind.into()),
                    weight: Some(weight),
                    link_key: None,
                    marks: Default::default(),
                    strength: None,
                });
            }
        }
    }

    let half_w = config.line_footprint.w.max(config.stanza_footprint.w) * 0.5;
    let half_h = config.line_footprint.h.max(config.stanza_footprint.h) * 0.5;
    let outer_x = config.radius.abs().max(config.stanza_radius.abs()) + half_w;
    let outer_y = config.radius.abs().max(config.stanza_radius.abs()) + half_h;
    scene.bounds = Rect::new(
        Vec2::new(-outer_x, -outer_y),
        Size2::new(outer_x * 2.0, outer_y * 2.0),
    );

    RosetteProjection {
        scene,
        coverage,
        interiors,
        meter,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RhymeKind {
    Perfect,
    Slant,
}

fn pronunciations_rhyme(left: &[Vec<Phone>], right: &[Vec<Phone>]) -> Option<RhymeKind> {
    let mut slant = false;
    for left in left {
        let left_syllables = syllabify(left, SYLLABLE_RULE);
        for right in right {
            let right_syllables = syllabify(right, SYLLABLE_RULE);
            if is_perfect_rhyme((left, &left_syllables), (right, &right_syllables)) {
                return Some(RhymeKind::Perfect);
            }
            slant |= is_slant_rhyme((left, &left_syllables), (right, &right_syllables));
        }
    }
    slant.then_some(RhymeKind::Slant)
}

fn scan_line(
    line_index: u32,
    line: &Line,
    lexicon: &impl PronunciationLexicon,
) -> Option<LineMeter> {
    let mut line_beats = Vec::new();
    let mut resolved_tokens = 0;
    for token in &line.tokens {
        let Some(pronunciation) = lexicon
            .pronunciations(&token.normalized)
            .and_then(|pronunciations| pronunciations.first())
        else {
            continue;
        };
        let syllables = syllabify(pronunciation, SYLLABLE_RULE);
        line_beats.extend(beats(
            pronunciation,
            &syllables,
            Mode::Accentual,
            WEIGHT_RULE,
        ));
        resolved_tokens += 1;
    }
    let scansion = scan_best(&line_beats, &Foot::COMMON)?;
    Some(LineMeter {
        line: line_index,
        beats: line_beats
            .into_iter()
            .map(|beat| match beat {
                Beat::Weak => MetricalBeat::Weak,
                Beat::Strong => MetricalBeat::Strong,
            })
            .collect(),
        foot: match scansion.meter.foot {
            Foot::Iamb => MetricalFoot::Iamb,
            Foot::Trochee => MetricalFoot::Trochee,
            Foot::Dactyl => MetricalFoot::Dactyl,
            Foot::Anapest => MetricalFoot::Anapest,
            _ => unreachable!("Mora's common-foot scan returned a non-common foot"),
        },
        feet: scansion.meter.feet,
        fit: scansion.fit(),
        overrun: scansion.overrun,
        regular: scansion.is_regular(),
        resolved_tokens,
    })
}

fn generation(document: &SourceRef, text: &str) -> u64 {
    let mut hasher = blake3::Hasher::new();
    hasher.update(document.adapter.as_bytes());
    hasher.update(&[0]);
    hasher.update(document.id.as_bytes());
    hasher.update(&[0]);
    hasher.update(text.as_bytes());
    let mut generation = [0; 8];
    generation.copy_from_slice(&hasher.finalize().as_bytes()[..8]);
    u64::from_le_bytes(generation)
}

fn interior_source(document: &SourceRef, kind: &str, start: usize, end: usize) -> SourceRef {
    SourceRef::new(
        "knot.document-interior",
        format!(
            "{}:{}#{}:bytes={start}..{end}",
            document.adapter, document.id, kind
        ),
    )
}

fn stanza_position(stanza: &Stanza, positions: &[Vec2], radius: f32) -> Vec2 {
    let (x, y) = stanza.lines.iter().fold((0.0, 0.0), |(x, y), line| {
        let position = positions[*line];
        let length = (position.x * position.x + position.y * position.y).sqrt();
        if length > f32::EPSILON {
            (x + position.x / length, y + position.y / length)
        } else {
            (x, y)
        }
    });
    let length = (x * x + y * y).sqrt();
    if length > f32::EPSILON {
        Vec2::new(radius * x / length, radius * y / length)
    } else {
        let first = positions[stanza.lines[0]];
        let first_length = (first.x * first.x + first.y * first.y).sqrt();
        if first_length > f32::EPSILON {
            Vec2::new(
                radius * first.x / first_length,
                radius * first.y / first_length,
            )
        } else {
            Vec2::ZERO
        }
    }
}

#[derive(Debug)]
struct Line {
    start: usize,
    end: usize,
    tokens: Vec<Token>,
}

#[derive(Debug)]
struct Stanza {
    start: usize,
    end: usize,
    lines: Vec<usize>,
}

#[derive(Debug)]
struct Token {
    start: usize,
    end: usize,
    text: String,
    normalized: String,
}

fn parse_document(text: &str) -> (Vec<Line>, Vec<Stanza>) {
    let mut lines = Vec::new();
    let mut stanza_lines = Vec::new();
    let mut stanzas = Vec::new();
    let mut cursor = 0;

    for segment in text.split_inclusive('\n') {
        let without_lf = segment.strip_suffix('\n').unwrap_or(segment);
        let raw = without_lf.strip_suffix('\r').unwrap_or(without_lf);
        let leading = raw.len() - raw.trim_start().len();
        let trimmed = raw.trim();

        if trimmed.is_empty() {
            finish_stanza(&lines, &mut stanza_lines, &mut stanzas);
            cursor += segment.len();
            continue;
        }

        let start = cursor + leading;
        let end = start + trimmed.len();
        let index = lines.len();
        lines.push(Line {
            start,
            end,
            tokens: tokens(trimmed, start),
        });
        stanza_lines.push(index);
        cursor += segment.len();
    }

    finish_stanza(&lines, &mut stanza_lines, &mut stanzas);
    (lines, stanzas)
}

fn finish_stanza(lines: &[Line], pending: &mut Vec<usize>, stanzas: &mut Vec<Stanza>) {
    let Some(first) = pending.first().copied() else {
        return;
    };
    let last = *pending.last().unwrap();
    stanzas.push(Stanza {
        start: lines[first].start,
        end: lines[last].end,
        lines: std::mem::take(pending),
    });
}

fn tokens(line: &str, absolute_start: usize) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut start = None;

    for (offset, character) in line.char_indices() {
        let in_word = character.is_alphabetic() || matches!(character, '\'' | '’');
        match (start, in_word) {
            (None, true) => start = Some(offset),
            (Some(word_start), false) => {
                push_token(&mut tokens, line, absolute_start, word_start, offset);
                start = None;
            },
            _ => {},
        }
    }
    if let Some(word_start) = start {
        push_token(&mut tokens, line, absolute_start, word_start, line.len());
    }
    tokens
}

fn push_token(
    tokens: &mut Vec<Token>,
    line: &str,
    absolute_start: usize,
    start: usize,
    end: usize,
) {
    let text = &line[start..end];
    if !text.chars().any(char::is_alphabetic) {
        return;
    }
    tokens.push(Token {
        start: absolute_start + start,
        end: absolute_start + end,
        text: text.to_owned(),
        normalized: text.replace('’', "'").to_ascii_lowercase(),
    });
}

#[cfg(test)]
mod tests;
