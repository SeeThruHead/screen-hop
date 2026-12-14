use std::collections::VecDeque;

use hop_codec::Rect;

const KEPT: usize = 16;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DamageLog {
    generation: u64,
    entries: VecDeque<(u64, Vec<Rect>)>,
}

impl DamageLog {
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn record(self, rects: Vec<Rect>) -> DamageLog {
        let generation = self.generation + 1;
        let kept = self.entries.len().min(KEPT - 1);
        let skip = self.entries.len() - kept;
        DamageLog {
            generation,
            entries: self
                .entries
                .into_iter()
                .skip(skip)
                .chain([(generation, rects)])
                .collect(),
        }
    }

    pub fn since(&self, painted: u64) -> Option<Vec<Rect>> {
        let oldest_kept = self
            .entries
            .front()
            .map_or(self.generation + 1, |(generation, _)| *generation);
        let complete = painted + 1 >= oldest_kept || painted == self.generation;
        complete.then(|| {
            self.entries
                .iter()
                .filter(|(generation, _)| *generation > painted)
                .flat_map(|(_, rects)| rects.iter().copied())
                .collect()
        })
    }
}
