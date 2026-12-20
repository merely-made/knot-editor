```rust
use mora::english::{SYLLABLE_RULE, WEIGHT_RULE, pronounce};
use mora::meter::{Foot, Mode, beats, scan_best};
use mora::sonance::is_perfect_rhyme;
use mora::syllable::syllabify;

let cat = pronounce("K AE1 T").unwrap();
let hat = pronounce("HH AE1 T").unwrap();
let cat_syllables = syllabify(&cat, SYLLABLE_RULE);
let hat_syllables = syllabify(&hat, SYLLABLE_RULE);

assert!(is_perfect_rhyme((&cat, &cat_syllables), (&hat, &hat_syllables)));

let line = pronounce("DH AH0 K AE1 T IH0 Z HH IY1 R").unwrap();
let syllables = syllabify(&line, SYLLABLE_RULE);
let line_beats = beats(&line, &syllables, Mode::Accentual, WEIGHT_RULE);
let scansion = scan_best(&line_beats, &Foot::COMMON).unwrap();
assert_eq!(scansion.meter.foot, Foot::Iamb);
assert_eq!(scansion.meter.feet, 2);
```
