#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class {
    Vowel,
    Glide,
    Liquid,
    Nasal,
    Fricative,
    Affricate,
    Stop,
}

impl Class {
    pub const fn sonority(self) -> u8 {
        match self {
            Class::Vowel => 6,
            Class::Glide => 5,
            Class::Liquid => 4,
            Class::Nasal => 3,
            Class::Fricative => 2,
            Class::Affricate => 1,
            Class::Stop => 0,
        }
    }

    pub const fn is_vowel(self) -> bool {
        matches!(self, Class::Vowel)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Stress {
    #[default]
    None,
    Unstressed,
    Secondary,
    Primary,
}

impl Stress {
    pub const fn is_prominent(self) -> bool {
        matches!(self, Stress::Primary | Stress::Secondary)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Phone {
    pub id: u16,
    pub class: Class,
    pub long: bool,
    pub stress: Stress,
}

impl Phone {
    pub const fn new(id: u16, class: Class) -> Self {
        Self { id, class, long: false, stress: Stress::None }
    }

    pub const fn with_long(self, long: bool) -> Self {
        Self { long, ..self }
    }

    pub const fn with_stress(self, stress: Stress) -> Self {
        Self { stress, ..self }
    }

    pub const fn is_vowel(self) -> bool {
        self.class.is_vowel()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sonority_is_ordered_vowel_down_to_stop() {
        assert!(Class::Vowel.sonority() > Class::Glide.sonority());
        assert!(Class::Glide.sonority() > Class::Liquid.sonority());
        assert!(Class::Liquid.sonority() > Class::Nasal.sonority());
        assert!(Class::Nasal.sonority() > Class::Fricative.sonority());
        assert!(Class::Fricative.sonority() > Class::Stop.sonority());
    }

    #[test]
    fn unmarked_stress_is_not_prominent() {
        assert!(!Stress::None.is_prominent());
        assert!(!Stress::Unstressed.is_prominent());
        assert!(Stress::Secondary.is_prominent());
        assert!(Stress::Primary.is_prominent());
    }
}
