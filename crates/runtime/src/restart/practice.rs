use super::*;

// Positions on a half-size preview of the calibrated 2560x1440 CN client.
// Each set samples distinct parts of the label, button or stage node.
type ColorSample = (u32, u32, [u8; 3]);
const WHITE: [u8; 3] = [255; 3];
const PRACTICE_BANNER: &[ColorSample] = &[(515, 57, [92, 4, 3]), (700, 60, [103, 10, 7])];

struct Checkpoint {
    name: &'static str,
    samples: &'static [ColorSample],
    click: (i32, i32),
    settle_ms: u64,
}

const ROUTE: &[Checkpoint] = &[
    Checkpoint {
        name: "abandon practice dialog",
        samples: &[
            (612, 104, WHITE),
            (925, 550, WHITE),
            (1070, 550, [113, 17, 17]),
            (199, 393, [238; 3]),
        ],
        click: (960, 554),
        settle_ms: 200,
    },
    Checkpoint {
        name: "mission failed",
        samples: &[(169, 325, WHITE), (173, 349, WHITE), (195, 398, WHITE)],
        click: (640, 660),
        settle_ms: 1000,
    },
    Checkpoint {
        name: "mission results",
        samples: &[(163, 201, WHITE), (305, 206, WHITE), (174, 107, WHITE)],
        click: (640, 660),
        settle_ms: 5000,
    },
    Checkpoint {
        name: "1-7 map node",
        samples: &[(610, 229, WHITE), (637, 230, WHITE), (364, 246, [47; 3])],
        click: (633, 236),
        settle_ms: 300,
    },
    Checkpoint {
        name: "stage practice button",
        samples: &[
            (1031, 637, WHITE),
            (1042, 637, WHITE),
            (1129, 649, [0, 143, 209]),
        ],
        click: (990, 660),
        settle_ms: 300,
    },
    Checkpoint {
        name: "squad start button",
        samples: &[(1040, 474, WHITE), (1092, 531, WHITE), (1064, 561, WHITE)],
        click: (1052, 490),
        settle_ms: 300,
    },
];

fn matches_screen(o: &Observation, samples: &[ColorSample]) -> Result<bool, RuntimeError> {
    let view = FrameView::new(&o.frame).map_err(RuntimeError::Observe)?;
    Ok(samples.iter().all(|&(x, y, reference)| {
        view.rgb(x * 2 + 1, y * 2 + 1).is_some_and(|rgb| {
            rgb.into_iter()
                .zip(reference)
                .all(|(a, b)| a.abs_diff(b) <= 36)
        })
    }))
}

impl<C: ClockBackend, I: InputBackend> AgentSession<C, I> {
    pub(super) fn restart_cn_practice(
        &mut self,
        config: &RestartConfig,
        before: Observation,
        rev: u64,
        dry: bool,
    ) -> Result<ActionReceipt, RuntimeError> {
        let valid = |o: &Observation| -> Result<bool, RuntimeError> {
            Ok((o.frame.width, o.frame.height) == (2560, 1440)
                && matches_screen(o, PRACTICE_BANNER)?)
        };
        require(
            &before.sample,
            "CN 1-7 rehearsal banner at 2560x1440 and minimum UI scale",
            self.trace.stage_name == "main_01-07"
                && self.config.ui_scaler == 0.0
                && valid(&before)?,
        )?;
        let click = |(x, y)| Action::UiClick(Point { x: x * 2, y: y * 2 });
        let menu = Action::UiClick(Point { x: 115, y: 91 });
        let mut steps = self.steps(menu, &before, true)?;
        for screen in ROUTE {
            steps.extend(self.steps(click(screen.click), &before, true)?);
        }
        if dry {
            return self.finish(&before, true, steps, None);
        }
        let mut current = self.checked(rev)?;
        require(
            &current.sample,
            "practice banner before opening menu",
            valid(&current)?,
        )?;
        self.control.host = Default::default();
        let started = Instant::now();
        let remaining = || config.timeout.saturating_sub(started.elapsed());
        self.restart_click(menu, &current, remaining())?;
        for (i, screen) in ROUTE.iter().enumerate() {
            let mut first_match = None;
            current = self.wait_restart_screen(screen.name, &current, &remaining, |o| {
                if !matches_screen(o, screen.samples)? {
                    first_match = None;
                    return Ok(false);
                }
                let ts = o.sample.capture_timestamp_ns;
                Ok(ts.saturating_sub(*first_match.get_or_insert(ts))
                    >= screen.settle_ms * 1_000_000)
            })?;
            if i + 1 == ROUTE.len() && config.wait_start_pause {
                self.control
                    .clock
                    .reset_timer()
                    .map_err(RuntimeError::Observe)?;
            }
            self.restart_click(click(screen.click), &current, remaining())?;
        }
        if config.wait_start_pause {
            current =
                self.wait_restart_screen("fresh 1-7 practice battle", &current, &remaining, |o| {
                    Ok(matches!(
                        o.sample.battle_state,
                        OneXPaused | OneXRunning | TwoXPaused | TwoXRunning
                    ) && valid(o)?)
                })?;
            current = self.pause_new_battle(current, &remaining)?;
        }
        self.control.check_abort()?;
        self.begin_new_battle(&current)?;
        self.finish(&current, false, steps, None)
    }
}
