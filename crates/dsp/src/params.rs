#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scale {
    Linear,
    Log,
    Curved,
    Integer,
    Toggle,
    Choice(&'static [&'static str]),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParamSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: &'static str,
    pub scale: Scale,
}

const CURVE: f32 = 3.0;

impl ParamSpec {
    pub const fn new(
        id: &'static str,
        name: &'static str,
        (min, max): (f32, f32),
        default: f32,
        unit: &'static str,
        scale: Scale,
    ) -> Self {
        Self { id, name, min, max, default, unit, scale }
    }

    pub const fn linear(id: &'static str, name: &'static str, range: (f32, f32), default: f32, unit: &'static str) -> Self {
        Self::new(id, name, range, default, unit, Scale::Linear)
    }

    pub const fn percent(id: &'static str, name: &'static str, default: f32) -> Self {
        Self::new(id, name, (0.0, 100.0), default, "%", Scale::Linear)
    }

    pub const fn hertz(id: &'static str, name: &'static str, range: (f32, f32), default: f32) -> Self {
        Self::new(id, name, range, default, "Hz", Scale::Log)
    }

    pub const fn millis(id: &'static str, name: &'static str, max: f32, default: f32) -> Self {
        Self::new(id, name, (0.0, max), default, "ms", Scale::Curved)
    }

    pub const fn integer(id: &'static str, name: &'static str, range: (f32, f32), default: f32, unit: &'static str) -> Self {
        Self::new(id, name, range, default, unit, Scale::Integer)
    }

    pub const fn toggle(id: &'static str, name: &'static str, on: bool) -> Self {
        Self::new(id, name, (0.0, 1.0), if on { 1.0 } else { 0.0 }, "", Scale::Toggle)
    }

    pub const fn choice(id: &'static str, name: &'static str, names: &'static [&'static str], default: usize) -> Self {
        Self::new(id, name, (0.0, names.len() as f32 - 1.0), default as f32, "", Scale::Choice(names))
    }

    pub fn clamp(&self, value: f32) -> f32 {
        let value = if value.is_finite() { value.clamp(self.min, self.max) } else { self.default };
        match self.scale {
            Scale::Integer | Scale::Toggle | Scale::Choice(_) => value.round(),
            _ => value,
        }
    }

    pub fn to_unit(&self, value: f32) -> f32 {
        let value = self.clamp(value);
        match self.scale {
            Scale::Log => (value / self.min).ln() / (self.max / self.min).ln(),
            Scale::Curved => ((value - self.min) / (self.max - self.min)).powf(1.0 / CURVE),
            _ if self.max > self.min => (value - self.min) / (self.max - self.min),
            _ => 0.0,
        }
    }

    pub fn from_unit(&self, unit: f32) -> f32 {
        let unit = unit.clamp(0.0, 1.0);
        self.clamp(match self.scale {
            Scale::Log => self.min * (self.max / self.min).powf(unit),
            Scale::Curved => self.min + (self.max - self.min) * unit.powf(CURVE),
            _ => self.min + (self.max - self.min) * unit,
        })
    }

    pub fn text(&self, value: f32) -> String {
        let value = self.clamp(value);
        match self.scale {
            Scale::Toggle => (if value > 0.5 { "On" } else { "Off" }).into(),
            Scale::Choice(names) => names.get(value as usize).copied().unwrap_or_default().into(),
            Scale::Integer => format!("{value:.0}{}{}", if self.unit.is_empty() { "" } else { " " }, self.unit),
            _ => match self.unit {
                "Hz" if value >= 1000.0 => format!("{:.2} kHz", value / 1000.0),
                "Hz" if value < 10.0 => format!("{value:.2} Hz"),
                "Hz" => format!("{value:.0} Hz"),
                "ms" if value >= 1000.0 => format!("{:.2} s", value / 1000.0),
                "" => format!("{value:.2}"),
                unit if value.abs() >= 100.0 => format!("{value:.0} {unit}"),
                unit => format!("{value:.1} {unit}"),
            },
        }
    }
}

pub const fn index(specs: &[ParamSpec], id: &str) -> usize {
    let mut at = 0;
    while at < specs.len() {
        if same(specs[at].id.as_bytes(), id.as_bytes()) {
            return at;
        }
        at += 1;
    }
    panic!("unknown parameter")
}

const fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut at = 0;
    while at < a.len() {
        if a[at] != b[at] {
            return false;
        }
        at += 1;
    }
    true
}

#[derive(Debug, Clone, Copy)]
pub struct Values<const N: usize> {
    specs: &'static [ParamSpec],
    values: [f32; N],
}

impl<const N: usize> Values<N> {
    pub fn new(specs: &'static [ParamSpec]) -> Self {
        Self { specs, values: std::array::from_fn(|i| specs[i].default) }
    }

    pub fn set(&mut self, index: usize, value: f32) -> bool {
        let Some(spec) = self.specs.get(index) else { return false };
        let value = spec.clamp(value);
        let changed = self.values[index] != value;
        self.values[index] = value;
        changed
    }

    pub fn get(&self, index: usize) -> f32 {
        self.values[index]
    }

    pub fn on(&self, index: usize) -> bool {
        self.values[index] > 0.5
    }

    pub fn part(&self, index: usize) -> f32 {
        self.values[index] * 0.01
    }

    pub fn seconds(&self, index: usize) -> f32 {
        self.values[index] * 0.001
    }

    pub fn whole(&self, index: usize) -> usize {
        self.values[index] as usize
    }
}
