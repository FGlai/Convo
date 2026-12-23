//! Opt-in measurements sent only to stderr. Never log prompts, model output,
//! endpoint strings, draft data, server arguments or request payloads.
use super::*;

#[derive(Default)]
pub(super) struct Diagnostics {
    epoch: Option<u64>,
    last: Option<(Owner, State, u64, u64, usize, bool, bool)>,
    frames: u64,
    first_drawn: bool,
    last_tick: Option<Instant>,
    longest_gap: Duration,
}

impl Diagnostics {
    pub(super) fn observe(
        &mut self,
        win: &Window,
        engine: &Engine,
        started: Instant,
        first_draw: Option<u128>,
    ) {
        if !self.first_drawn
            && let Some(millis) = first_draw
        {
            let gpu = win.gpu_specs();
            eprintln!(
                "{}",
                json!({
                    "event":"surface","firstFrameMs":millis,
                    "renderer":"GPUI / Direct3D 11",
                    "adapter":gpu.as_ref().map(|g|&g.device_name),
                    "software":gpu.map(|g|g.is_software_emulated)
                })
            );
            self.first_drawn = true;
        }
        if self.epoch != Some(engine.epoch) {
            self.epoch = Some(engine.epoch);
            self.frames = 0;
            self.last_tick = None;
            self.longest_gap = Duration::ZERO;
            self.last = None;
        }
        self.frames += 1;
        let now = Instant::now();
        if let Some(previous) = self.last_tick.replace(now) {
            self.longest_gap = self.longest_gap.max(now - previous);
        }
        let stream = engine.response_stream();
        let counters = (
            engine.owner,
            engine.state,
            stream.trace.received,
            stream.trace.errors,
            engine.stream.forest.nodes.len(),
            engine.confirmation.is_some(),
            stream.in_line(),
        );
        if self.last == Some(counters) {
            return;
        }
        self.last = Some(counters);
        eprintln!(
            "{}",
            json!({
                "event":"render","sinceLaunchMs":started.elapsed().as_millis(),
                "epoch":engine.epoch,"state":format!("{:?}",engine.state).to_lowercase(),
                "source":format!("{:?}",engine.owner).to_lowercase(),
                "visibleNodes":engine.stream.forest.visible_count(),"lines":stream.trace.received,
                "characters":stream.trace.chars,"errors":stream.trace.errors,"partial":stream.in_line(),
                "confirming":engine.confirmation.is_some(),"busy":engine.busy.is_some(),
                "renderPasses":self.frames,"longestGapMs":self.longest_gap.as_millis(),
                "generationMs":engine.elapsed.as_millis(),"firstNodeMs":engine.first_node.map(|d|d.as_millis())
            })
        );
    }
}
