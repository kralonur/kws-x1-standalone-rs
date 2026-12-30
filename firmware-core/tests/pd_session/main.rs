//! Whole sessions as the firmware runs them: the port, the `pd-sink` engine and
//! [`Selection`], against simulated registers and the `pd-source` engine as charger.
#[path = "../../../firmware/src/pd_spr_phy.rs"]
mod board;
mod chip;
#[path = "../../../firmware/src/pd_cc.rs"]
#[allow(dead_code, unused_imports)]
mod pd_cc;
#[path = "../../../firmware/src/pd_sniff.rs"]
#[allow(dead_code, unused_imports)]
mod pd_sniff;

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
};

use board::{BOARD, EMARKER};
use chip::{Bus, Chip, Source, Supply, To, simulate};
use embassy_futures::select::{Either4, select, select4};
use embassy_time::{Delay, Duration, Instant, Timer};
use firmware_core::{
    buttons::PdCommand,
    pd_partner::Answer,
    pd_spr::{self, EprOffer, EprState, Selection, Supply as Kind},
};
use fusb302_pd::{
    observation::{Observation, Recorder, SprObservation},
    port::{self, HardReset, Port, Shared, Trace},
    snapshot::snapshot,
    startup::{Listen, Report},
};
use pd_message::{
    status::LocalSourceCaps,
    units::{Milliamps, Milliwatts},
};
use pd_source::{CableConnection, Command, Config, Event, Offer, Rating};

/// `ina226::INIT`: a new reading this often, the average since the last one.
const SENSOR_MS: u64 = 141;
const CONTROL_MS: u64 = 10;

struct Charger<'a> {
    offer: Offer,
    commands: &'a RefCell<VecDeque<Command>>,
    events: &'a RefCell<Vec<Event>>,
}

impl pd_source::Policy for Charger<'_> {
    fn offer(&mut self) -> Offer {
        self.offer
    }

    fn event(&mut self, event: Event) {
        println!("{:>6} charger: {event:?}", Instant::now().as_millis());
        self.events.borrow_mut().push(event);
    }

    async fn command(&mut self) -> Command {
        loop {
            if let Some(command) = self.commands.borrow_mut().pop_front() {
                return command;
            }
            Timer::after_millis(1).await;
        }
    }
}

fn charger(watts: u32) -> (Config, Offer) {
    let pdp = Milliwatts(watts * 1_000);
    let epr = watts > 100;
    let config = Config {
        maximum_pdp: pdp,
        guaranteed_pdp: pdp,
        dynamic_power: false,
        epr,
        cable: CableConnection::Captive {
            max_current: Milliamps(5_000),
            epr,
        },
        usb_communications: false,
        dual_role_data: false,
        dual_role_power: false,
        usb_suspend: false,
        extended: LocalSourceCaps::default(),
    };
    let offer = Offer::standard(Rating {
        maximum: pdp,
        guaranteed: pdp,
        present: pdp,
        avs: true,
        pps: true,
        epr,
    });
    (config, offer.expect("valid rating"))
}

/// What a test sees and does while the session runs.
struct Meter<'a> {
    chip: &'a RefCell<Chip>,
    selection: &'a Selection<'a>,
    observation: &'a RefCell<Observation>,
    commands: &'a RefCell<VecDeque<Command>>,
    events: &'a RefCell<Vec<Event>>,
}

impl Meter<'_> {
    fn spr(&self) -> SprObservation {
        self.observation.borrow().spr.expect("no session")
    }

    fn vbus(&self) -> u32 {
        self.chip.borrow().vbus
    }

    async fn until(&self, what: &str, limit_ms: u64, ready: impl Fn(&Self) -> bool) {
        let limit = Instant::now() + Duration::from_millis(limit_ms);
        while !ready(self) {
            assert!(
                Instant::now() < limit,
                "no {what}: {:#?} {:?}",
                self.spr(),
                self.events.borrow()
            );
            Timer::after_millis(CONTROL_MS).await;
        }
    }

    async fn contract(&self, mv: u16, supply: fn(&Kind) -> bool) {
        self.until("contract", 3_000, |m| {
            let spr = m.spr();
            m.selection.is_idle() | (spr.epr_state == EprState::Active)
                && spr.target_mv == mv
                && supply(&spr.supply)
                && !m.selection.has_pending()
                && m.vbus() == u32::from(mv)
        })
        .await;
    }

    /// The first contract, and everything that the meter asks the charger by itself.
    async fn settled(&self) {
        self.contract(5_000, |s| *s == Kind::Fixed).await;
        self.until("answers", 10_000, |m| {
            let partner = m.spr().partner;
            !matches!(partner.manufacturer, Answer::Pending)
                && !matches!(partner.source_info, Answer::Pending)
                && !matches!(partner.status, Answer::Pending)
        })
        .await;
        Timer::after_millis(1_000).await;
    }

    async fn port_identity(&self) {
        self.until("identity", 5_000, |m| {
            m.spr()
                .partner
                .port
                .is_some_and(|p| !p.identity.is_pending())
        })
        .await;
    }

    async fn select(&self, commands: &[PdCommand]) {
        for &command in commands {
            self.selection.apply(command);
            Timer::after_millis(CONTROL_MS).await;
        }
        self.selection.apply(PdCommand::Confirm);
    }
}

#[derive(Debug)]
enum End {
    /// The test itself has finished.
    Script,
    Radio(Option<HardReset>),
}

fn describe(trace: &Trace) -> String {
    match trace {
        Trace::Received(message) => format!("< {:02x?}", message.bytes()),
        other => format!("{other:x?}"),
    }
}

/// One session until `script` ends or the radio stops.
fn session(
    chip: &RefCell<Chip>,
    source: Option<(Config, Offer)>,
    script: impl AsyncFnOnce(&Meter<'_>),
) -> End {
    session_as(chip, source, None, script)
}

/// The same with the meter's plug in the charger if there is a `plug` identity.
fn session_as(
    chip: &RefCell<Chip>,
    source: Option<(Config, Offer)>,
    plug: Option<[u32; 4]>,
    script: impl AsyncFnOnce(&Meter<'_>),
) -> End {
    let commands = RefCell::default();
    let events = RefCell::default();
    let charger = async {
        if let Some((config, offer)) = source {
            let mut policy = Charger {
                offer,
                commands: &commands,
                events: &events,
            };
            let result = pd_source::run(
                &mut Source::new(chip),
                &mut Supply(chip),
                &mut policy,
                config,
            )
            .await;
            panic!("charger: {result:?}");
        }
        std::future::pending::<()>().await;
    };
    let meter = async {
        let report = Report {
            status: [2, if plug.is_some() { 2 } else { 0 }],
            listen: plug.map(|_| Listen {
                traffic: Some(1),
                ..Listen::default()
            }),
            after: snapshot(&mut Bus(chip)).await.expect("snapshot"),
        };
        let setup = port::start(Bus(chip), &BOARD, &report, 5_000, plug)
            .await
            .expect("start");
        let shared = Shared::new(&BOARD);
        let selection = Selection::new(&shared);
        let observation = RefCell::new(Observation::new());
        selection.show(&mut observation.borrow_mut());
        let mut recorder = Recorder::new(None);
        let watch = |at: Instant, trace| {
            println!("{:>6} {}", at.as_millis(), describe(&trace));
            recorder.record(&mut observation.borrow_mut(), at, &trace);
        };
        let failure = Cell::new(None);
        let engine = async {
            let Err(error) =
                pd_sink::run(&mut Port(&shared), &mut &selection, pd_spr::config()).await;
            println!("engine: {error:?}");
            failure.set(Some(error));
            shared.stop();
            std::future::pending::<()>().await;
        };
        let controls = async {
            let mut since = Instant::now();
            let (mut sum, mut samples) = (0, 0);
            shared.set_vbus(5_000);
            loop {
                for _ in 0..CONTROL_MS {
                    Timer::after_millis(1).await;
                    sum += chip.borrow().vbus;
                    samples += 1;
                }
                if since.elapsed().as_millis() >= SENSOR_MS {
                    shared.set_vbus(sum / samples);
                    (sum, samples, since) = (0, 0, Instant::now());
                }
                if shared.hard_reset().is_some() {
                    shared.stop();
                }
                selection.show(&mut observation.borrow_mut());
                selection.resume_5v_query();
            }
        };
        let meter = Meter {
            chip,
            selection: &selection,
            observation: &observation,
            commands: &commands,
            events: &events,
        };
        let radio = port::drive(&shared, &BOARD, setup, Bus(chip), None, watch);
        let end = match select4(radio, engine, controls, script(&meter)).await {
            Either4::First(stop) => {
                println!("radio: {stop:?}");
                End::Radio(shared.hard_reset())
            }
            _ => End::Script,
        };
        port::restore(Bus(chip), &BOARD).await.expect("restore");
        end
    };
    simulate(async {
        match select(charger, meter).await {
            embassy_futures::select::Either::Second(end) => end,
            _ => unreachable!(),
        }
    })
}

fn completes(chip: Chip, watts: u32, script: impl AsyncFnOnce(&Meter<'_>)) {
    let end = session(&RefCell::new(chip), Some(charger(watts)), script);
    assert!(matches!(end, End::Script), "{end:?}");
}

fn no_resets(meter: &Meter<'_>) {
    let events = meter.events.borrow();
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, Event::SoftReset | Event::HardReset)),
        "{events:?}"
    );
}

#[test]
fn asks_the_charger_after_the_first_contract() {
    completes(Chip::new(), 65, async |meter| {
        meter.settled().await;
        let partner = meter.spr().partner;
        println!("{partner:?}");
        assert!(matches!(partner.revision, Answer::Value(_)));
        assert!(matches!(partner.source_info, Answer::Value(_)));
        assert!(matches!(partner.status, Answer::Value(_)));
        let caps = meter.observation.borrow().capabilities.expect("no offer");
        assert!(caps.count >= 5);
        no_resets(meter);
    });
}

#[test]
fn changes_the_fixed_voltage() {
    completes(Chip::new(), 65, async |meter| {
        meter.settled().await;
        for mv in [9_000, 15_000, 20_000] {
            meter.select(&[PdCommand::StepFixed(1)]).await;
            meter.contract(mv, |s| *s == Kind::Fixed).await;
        }
        for mv in [15_000, 9_000, 5_000] {
            meter.select(&[PdCommand::StepFixed(-1)]).await;
            meter.contract(mv, |s| *s == Kind::Fixed).await;
        }
        no_resets(meter);
    });
}

#[test]
fn holds_and_changes_a_pps_contract() {
    completes(Chip::new(), 65, async |meter| {
        meter.settled().await;
        meter.select(&[PdCommand::PpsVoltage(0)]).await;
        meter.contract(5_000, |s| matches!(s, Kind::Pps(_))).await;
        meter.select(&[PdCommand::PpsVoltage(2_020)]).await;
        meter.contract(7_020, |s| matches!(s, Kind::Pps(_))).await;
        let before = meter.spr().target_ma;
        // More than one Request may change (iPpsCLLoadStep), down and up again.
        for (delta, ma) in [(-1_200, before - 1_200), (1_200, before)] {
            meter.select(&[PdCommand::PpsCurrent(delta)]).await;
            meter
                .until("current", 5_000, |m| {
                    m.spr().target_ma == ma && m.selection.is_idle()
                })
                .await;
        }
        // The charger resets after 15 s without a Request (tPPSTimeout).
        Timer::after_secs(40).await;
        assert_eq!(meter.vbus(), 7_020);
        meter.select(&[PdCommand::StepFixed(0)]).await;
        meter.contract(5_000, |s| *s == Kind::Fixed).await;
        no_resets(meter);
    });
}

#[test]
fn uses_the_adjustable_supply() {
    completes(Chip::new(), 65, async |meter| {
        meter.settled().await;
        meter.select(&[PdCommand::AvsVoltage(0)]).await;
        meter
            .until("AVS", 3_000, |m| {
                matches!(m.spr().supply, Kind::Avs(_)) && m.selection.is_idle()
            })
            .await;
        let start = meter.spr().target_mv;
        meter.select(&[PdCommand::AvsVoltage(1_500)]).await;
        meter
            .contract(start + 1_500, |s| matches!(s, Kind::Avs(_)))
            .await;
        no_resets(meter);
    });
}

#[test]
fn enters_and_leaves_epr() {
    completes(Chip::new(), 140, async |meter| {
        meter.settled().await;
        assert!(meter.selection.epr_capable());
        meter.selection.apply(PdCommand::QueryEpr);
        meter
            .until("EPR offer", 3_000, |m| {
                matches!(m.selection.epr_offer(), EprOffer::Received(..))
            })
            .await;
        for _ in 0..4 {
            meter.selection.apply(PdCommand::StepFixed(1));
        }
        assert_eq!(meter.spr().target_mv, 5_000);
        meter.selection.apply(PdCommand::Confirm);
        meter.contract(28_000, |s| *s == Kind::Fixed).await;
        assert_eq!(meter.selection.epr_state(), EprState::Active);
        Timer::after_secs(10).await;
        assert_eq!(meter.vbus(), 28_000);
        assert!(meter.spr().epr_keep_alives > 10);
        assert!(meter.spr().epr_max_silence_ms < 500);
        // Back is held: the session ends from an SPR contract.
        meter
            .until("exit", 5_000, |m| {
                m.selection.request_epr_exit();
                m.selection.is_idle()
            })
            .await;
        assert_eq!(meter.vbus(), 5_000);
        no_resets(meter);
    });
}

/// Passive, 5 A, EPR capable.
const CABLE: [u32; 4] = [0x1860_1234, 0, 0x5678_0000, 0x000a_4640];

#[test]
fn reads_the_cable_from_a_higher_voltage() {
    let mut chip = Chip::new();
    chip.marker = Some(CABLE);
    completes(chip, 65, async |meter| {
        meter.settled().await;
        meter.select(&[PdCommand::StepFixed(1)]).await;
        meter.contract(9_000, |s| *s == Kind::Fixed).await;
        meter.selection.apply(PdCommand::QueryCable);
        meter
            .until("cable", 6_000, |m| {
                m.spr().cable_report.is_some() && !m.selection.cable_active()
            })
            .await;
        let report = meter.spr().cable_report.expect("report");
        println!("{report:?}");
        assert_eq!(meter.vbus(), 5_000);
        assert_eq!(report.objects[1..5], CABLE);
        assert!(!meter.spr().vconn_on);
        // The contract is still alive.
        meter.select(&[PdCommand::StepFixed(1)]).await;
        meter.contract(9_000, |s| *s == Kind::Fixed).await;
        no_resets(meter);
    });
}

#[test]
fn survives_a_cable_without_a_marker() {
    completes(Chip::new(), 65, async |meter| {
        meter.settled().await;
        meter.selection.apply(PdCommand::QueryCable);
        meter
            .until("cable", 6_000, |m| {
                m.spr().cable_report.is_some() && !m.selection.cable_active()
            })
            .await;
        println!("{:?}", meter.spr().cable_report);
        meter.select(&[PdCommand::StepFixed(1)]).await;
        meter.contract(9_000, |s| *s == Kind::Fixed).await;
        no_resets(meter);
    });
}

#[test]
fn scans_the_port() {
    completes(Chip::new(), 65, async |meter| {
        meter.settled().await;
        meter.selection.apply(PdCommand::QueryPort);
        meter.port_identity().await;
        println!("{:?}", meter.spr().partner.port);
        no_resets(meter);
    });
}

#[test]
fn port_scan_survives_a_new_offer_during_settling() {
    // QUERY_SETTLE in the sink policy. RX cancels the command wait before
    // this gate opens; the scan must resume without a second button press.
    const SETTLE_MS: u64 = 500;
    completes(Chip::new(), 65, async |meter| {
        meter.settled().await;
        let start = Instant::now();
        meter.selection.apply(PdCommand::QueryPort);
        let before = meter.events.borrow().len();
        meter.commands.borrow_mut().push_back(Command::UpdateOffer);
        meter
            .until("renewed contract", SETTLE_MS, |m| {
                m.events.borrow()[before..]
                    .iter()
                    .any(|e| matches!(e, Event::Contract(_)))
            })
            .await;
        meter.port_identity().await;
        assert!(start.elapsed() >= Duration::from_millis(SETTLE_MS));
        no_resets(meter);
    });
}

#[test]
fn follows_a_new_offer() {
    completes(Chip::new(), 65, async |meter| {
        meter.settled().await;
        meter.select(&[PdCommand::StepFixed(1)]).await;
        meter.contract(9_000, |s| *s == Kind::Fixed).await;
        meter.commands.borrow_mut().push_back(Command::UpdateOffer);
        Timer::after_secs(2).await;
        meter.contract(9_000, |s| *s == Kind::Fixed).await;
        no_resets(meter);
    });
}

#[test]
fn starts_despite_a_charger_that_never_permits_it() {
    let mut chip = Chip::new();
    chip.strict = true;
    completes(chip, 65, async |meter| {
        meter.settled().await;
        meter.select(&[PdCommand::StepFixed(1)]).await;
        meter.contract(9_000, |s| *s == Kind::Fixed).await;
        assert_eq!(meter.spr().sink_tx_cause, b'Q');
    });
}

#[test]
fn recovers_from_a_lost_request() {
    let mut chip = Chip::new();
    chip.deaf = 1;
    completes(chip, 65, async |meter| {
        meter.settled().await;
    });
}

/// A Request that misses tReceiverResponse still beats the Soft Reset that would
/// follow none.
#[test]
fn a_slow_bus_does_not_cost_the_contract() {
    for delay in [9, 14] {
        let mut chip = Chip::new();
        chip.gate_delay_ms = delay;
        completes(chip, 65, async |meter| {
            meter.contract(5_000, |s| *s == Kind::Fixed).await;
            no_resets(meter);
        });
    }
}

/// Seen on a real charger: a Protocol Error (USB PD Table 7.1), but one that must not
/// end in a Hard Reset, which cuts the meter's own supply.
#[test]
fn copes_with_a_question_before_the_answer() {
    let mut chip = Chip::new();
    chip.interrupts = true;
    completes(chip, 65, async |meter| {
        meter.settled().await;
        meter.select(&[PdCommand::StepFixed(1)]).await;
        meter.contract(9_000, |s| *s == Kind::Fixed).await;
        const GET_REVISION: u16 = 0x18;
        let chip = meter.chip.borrow();
        let asked = |&&(_, header): &&(To, u16)| header & 0xf01f == GET_REVISION;
        assert_eq!(chip.sent.iter().filter(asked).count(), 1);
    });
}

#[test]
fn ends_with_a_hard_reset_of_the_charger() {
    let chip = RefCell::new(Chip::new());
    let end = session(&chip, Some(charger(65)), async |meter| {
        meter.settled().await;
        meter.commands.borrow_mut().push_back(Command::HardReset);
        Timer::after_secs(5).await;
    });
    assert!(
        matches!(end, End::Radio(Some(HardReset::Received))),
        "{end:?}"
    );
}

#[test]
fn a_silent_port_is_no_failure() {
    let end = session(&RefCell::new(Chip::new()), None, async |meter| {
        meter
            .until("silence", 5_000, |m| m.selection.is_silent())
            .await;
        assert_eq!(meter.observation.borrow().rx_packets, 0);
        assert!(meter.chip.borrow().sent.is_empty());
    });
    assert!(matches!(end, End::Script), "{end:?}");
}

#[test]
fn verified_recoveries_pd2_ping_and_busy_gate_do_not_end_the_port() {
    use pd_phy::{Phy, Sop, TxError, TxMode};
    let chip = RefCell::new(Chip::new());
    simulate(async {
        let report = Report {
            status: [2, 0],
            listen: None,
            after: snapshot(&mut Bus(&chip)).await.unwrap(),
        };
        let setup = port::start(Bus(&chip), &BOARD, &report, 5_000, None)
            .await
            .unwrap();
        let shared = Shared::new(&BOARD);
        shared.set_vbus(5_000);
        let recovered = Cell::new(0);
        let radio = port::drive(&shared, &BOARD, setup, Bus(&chip), None, |_, trace| {
            if matches!(trace, Trace::Recovered(_)) {
                recovered.set(recovered.get() + 1);
            }
        });
        let check = async {
            let mut port = Port(&shared);
            let mut source = Source::new(&chip);
            for _ in 0..12 {
                chip.borrow_mut().events[2] = 2; // I_COLLISION
                Timer::after_millis(10).await;
            }
            assert_eq!(recovered.get(), 12);
            chip.borrow_mut().gate_fault = true;
            assert!(matches!(
                port.transmit(Sop::Sop, &[0x87, 0], TxMode::StartAms).await,
                Err(TxError::Deferred)
            ));
            assert_eq!(recovered.get(), 13);
            assert!(chip.borrow().sent.is_empty());
            source.say(To::Port, &[0x65, 1]).await.unwrap(); // ignored PD2 Ping
            port.receive(&mut [0; 30]).await.unwrap();
            Timer::after_millis(50).await;
            port.transmit(Sop::Sop, &[0x47, 0], TxMode::Normal)
                .await
                .unwrap();
            assert_eq!(chip.borrow().sent.as_slice(), &[(To::Port, 0x47)]);
            port.transmit(Sop::Sop, &[0x48, 2], TxMode::Normal)
                .await
                .unwrap();
            source
                .say(To::Port, &[0x64, 0x13, 0x2c, 0x91, 1, 0])
                .await
                .unwrap();
            let mut buf = [0; 30];
            let reply = port.receive(&mut buf).await.unwrap();
            assert_eq!(&buf[..reply.len], &[0x64, 0x13, 0x2c, 0x91, 1, 0]);
            Timer::after_millis(50).await;
            port.transmit(Sop::Sop, &[0x47, 4], TxMode::Normal)
                .await
                .unwrap();
            assert_eq!(
                chip.borrow().sent.as_slice(),
                &[(To::Port, 0x47), (To::Port, 0x248), (To::Port, 0x447)]
            );
            source.say(To::Port, &[0x68, 5]).await.unwrap(); // Get_Sink_Cap
            port.receive(&mut [0; 30]).await.unwrap();
            Timer::after_millis(15).await;
            chip.borrow_mut().gate_delay_ms = 5; // too late by the time the bus is free
            assert!(matches!(
                port.transmit(Sop::Sop, &[0x44, 6], TxMode::Normal).await,
                Err(TxError::NoGoodCrc)
            ));
            assert_eq!(chip.borrow().gate_delay_ms, 0);
            assert_eq!(chip.borrow().sent.len(), 3);
            chip.borrow_mut().gate_delay_ms = 11; // a slow bus is no busy line
            port.transmit(Sop::Sop, &[0x47, 8], TxMode::Normal)
                .await
                .unwrap();
            assert_eq!(chip.borrow().sent.len(), 4);
            // A real SOP arrives while the board task waits for the bus.
            chip.borrow_mut().gate_delay_ms = 4;
            let (tx, rx) = embassy_futures::join::join(
                port.transmit(Sop::Sop, &[0x47, 10], TxMode::Normal),
                source.say(To::Port, &[0x68, 7]),
            )
            .await;
            rx.unwrap();
            assert!(matches!(tx, Err(TxError::Discarded)));
            let mut buf = [0; 30];
            let frame = port.receive(&mut buf).await.unwrap();
            assert_eq!(&buf[..frame.len], &[0x68, 7]);
            assert!(shared.is_quiet());
            assert_eq!(chip.borrow().sent.len(), 4);
            // The charger repeats its message while the radio starts over.
            chip.borrow_mut().after_flush = Some(vec![0x68, 9]);
            chip.borrow_mut().events[2] = 2; // I_COLLISION
            let frame = port.receive(&mut buf).await.unwrap();
            assert_eq!(&buf[..frame.len], &[0x68, 9]);
            assert_eq!(recovered.get(), 14);
        };
        assert!(matches!(
            select(radio, check).await,
            embassy_futures::select::Either::Second(())
        ));
    });
}

#[test]
fn ordered_transmit_consumes_pending_reset_once_and_preserves_later_sop() {
    use pd_phy::{Phy, RxError, SinkPhy, Sop, TxError, TxMode};
    let chip = RefCell::new(Chip::new());
    simulate(async {
        let report = Report {
            status: [2, 0],
            listen: None,
            after: snapshot(&mut Bus(&chip)).await.unwrap(),
        };
        let setup = port::start(Bus(&chip), &BOARD, &report, 5_000, None)
            .await
            .unwrap();
        let shared = Shared::new(&BOARD);
        shared.set_vbus(5_000);
        let radio = port::drive(&shared, &BOARD, setup, Bus(&chip), None, |_, _| {});
        let check = async {
            let mut port = Port(&shared);
            let mut source = Source::new(&chip);
            chip.borrow_mut().events[0] = 1; // I_HARDRST, no TX in flight
            Timer::after_millis(10).await;
            assert_eq!(shared.hard_reset(), Some(HardReset::Received));
            assert!(!shared.is_quiet());
            assert!(!port.sink_tx_ok().await.unwrap());
            source.say(To::Port, &[0xa8, 1]).await.unwrap();
            Timer::after_millis(10).await;
            // Policy orders TX before calling receive. First report the reset,
            // then the actual displacement, with no write for either order.
            let tx = [0x87, 0];
            assert!(matches!(
                port.transmit(Sop::Sop, &tx, TxMode::Normal).await,
                Err(TxError::HardReset)
            ));
            assert!(matches!(
                port.transmit(Sop::Sop, &tx, TxMode::Normal).await,
                Err(TxError::Discarded)
            ));
            let mut buf = [0; 30];
            let frame = port.receive(&mut buf).await.unwrap();
            assert_eq!(&buf[..frame.len], &[0xa8, 1]);
            assert!(shared.is_quiet());
            assert!(chip.borrow().sent.is_empty());
            assert_eq!(shared.hard_reset(), Some(HardReset::Received)); // telemetry stays latched

            // Reverse the race. RX reports the next reset, so a later send must
            // not report it again or drop the next packet.
            chip.borrow_mut().events[0] = 1;
            Timer::after_millis(10).await;
            assert!(matches!(
                port.receive(&mut buf).await,
                Err(RxError::HardReset)
            ));
            assert!(shared.is_quiet());
            port.transmit(Sop::Sop, &tx, TxMode::Normal).await.unwrap();
            assert_eq!(chip.borrow().sent.as_slice(), &[(To::Port, 0x87)]);
        };
        assert!(matches!(
            select(radio, check).await,
            embassy_futures::select::Either::Second(())
        ));
    });
}

#[test]
fn attached_recovery_and_stale_permission_follow_real_bus_samples() {
    use pd_phy::SinkPhy;
    let chip = RefCell::new(Chip::new());
    chip.borrow_mut().strict = true;
    simulate(async {
        let report = Report {
            status: [2, 0],
            listen: None,
            after: snapshot(&mut Bus(&chip)).await.unwrap(),
        };
        let setup = port::start(Bus(&chip), &BOARD, &report, 5_000, None)
            .await
            .unwrap();
        let shared = Shared::new(&BOARD);
        shared.set_vbus(5_000);
        let radio = port::drive(&shared, &BOARD, setup, Bus(&chip), None, |_, _| {});
        let check = async {
            let mut port = Port(&shared);
            Timer::after_millis(120).await;
            assert!(port.sink_tx_ok().await.unwrap());
            chip.borrow_mut().events[2] = 0x40; // intervening I_ACTIVITY
            Timer::after_millis(10).await;
            assert!(!port.sink_tx_ok().await.unwrap());
            Timer::after_millis(110).await;
            assert!(port.sink_tx_ok().await.unwrap());
            chip.borrow_mut().reset_during_recovery = true;
            chip.borrow_mut().events[2] = 2; // collision triggers attached recovery
            Timer::after_millis(20).await;
            assert_eq!(shared.hard_reset(), Some(HardReset::Received));
            assert_eq!(shared.flags()[0] & 1, 1);
            assert_eq!(shared.flags()[2] & 0x42, 0x42);
            assert!(!port.sink_tx_ok().await.unwrap());
        };
        assert!(matches!(
            select(radio, check).await,
            embassy_futures::select::Either::Second(())
        ));
    });
}

/// The charger resets after 15 s without a Request (tPPSTimeout). A PPS contract may go
/// down to 3.3 V, which is below the controller's own VBUS threshold.
#[test]
fn asks_below_the_controllers_vbus_threshold() {
    use pd_phy::{Phy, SinkPhy, Sop, TxMode};
    let chip = RefCell::new(Chip::new());
    simulate(async {
        let report = Report {
            status: [2, 0],
            listen: None,
            after: snapshot(&mut Bus(&chip)).await.unwrap(),
        };
        let setup = port::start(Bus(&chip), &BOARD, &report, 5_000, None)
            .await
            .unwrap();
        let shared = Shared::new(&BOARD);
        let radio = port::drive(&shared, &BOARD, setup, Bus(&chip), None, |_, _| {});
        let engine = async {
            let mut port = Port(&shared);
            chip.borrow_mut().vbus = 3_300;
            shared.set_vbus(3_300);
            Timer::after_millis(20).await;
            assert!(port.sink_tx_ok().await.unwrap());
            for (header, mode) in [(0x87, TxMode::StartAms), (0x287, TxMode::Normal)] {
                let frame = u16::to_le_bytes(header);
                port.transmit(Sop::Sop, &frame, mode).await.unwrap();
            }
        };
        select(radio, engine).await;
        assert_eq!(chip.borrow().sent, [(To::Port, 0x87), (To::Port, 0x287)]);
    });
}

/// With the meter's plug in the charger, the meter is the cable.
#[test]
fn answers_as_the_cable() {
    let chip = RefCell::new(Chip::new());
    chip.borrow_mut().marker = None;
    simulate(async {
        let report = Report {
            status: [2, 2],
            listen: Some(Listen {
                traffic: Some(1),
                ..Listen::default()
            }),
            after: snapshot(&mut Bus(&chip)).await.expect("snapshot"),
        };
        let setup = port::start(Bus(&chip), &BOARD, &report, 5_000, Some(EMARKER))
            .await
            .expect("start");
        let shared = Shared::new(&BOARD);
        let radio = port::drive(&shared, &BOARD, setup, Bus(&chip), None, |_, _| {});
        let source = async {
            let mut source = Source::new(&chip);
            for id in 0..3_u16 {
                // Discover Identity, PD 3.x, from the charger to the plug.
                let header = 15 | 2 << 6 | id << 9 | 1 << 12;
                let mut frame = header.to_le_bytes().to_vec();
                frame.extend(0xff00_a001_u32.to_le_bytes());
                source.say(To::Near, &frame).await.expect("no GoodCRC");
                let mut buffer = [0; 64];
                let reply = pd_phy::Phy::receive(&mut source, &mut buffer)
                    .await
                    .unwrap();
                let words: Vec<_> = buffer[2..reply.len]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| u32::from_le_bytes(*b))
                    .collect();
                assert_eq!(words[0], 0xff00_a041);
                assert_eq!(words[1..], EMARKER);
                assert_eq!(u16::from_le_bytes([buffer[0], buffer[1]]) >> 9 & 7, id);
                Timer::after_millis(50).await;
            }
        };
        select(radio, source).await;
    });
}

/// A charger that only believes a plug offers 5 A to the meter as the cable, also after
/// a collision before the first offer.
#[test]
fn gets_the_five_amp_offer_as_the_cable() {
    let chip = RefCell::new(Chip::new());
    let (mut config, offer) = charger(100);
    config.cable = CableConnection::Marked;
    let end = session_as(&chip, Some((config, offer)), Some(EMARKER), async |meter| {
        meter.chip.borrow_mut().events[2] |= 0x02;
        meter.contract(5_000, |s| *s == Kind::Fixed).await;
        let offer = meter.observation.borrow().capabilities.expect("no offer");
        let highest = offer.objects[..usize::from(offer.count)]
            .iter()
            .filter(|object| object.raw >> 30 == 0)
            .map(|object| (object.raw & 0x3ff) * 10)
            .max();
        assert_eq!(highest, Some(5_000));
        no_resets(meter);
    });
    assert!(matches!(end, End::Script), "{end:?}");
}

async fn passive_sniffer(bus: &mut Bus<'_>) -> fusb302_pd::sniffer::ActiveSniffer {
    let before = snapshot(bus).await.unwrap();
    let released = pd_cc::passive().release(bus, before).await.unwrap();
    pd_sniff::once()
        .start(bus, &mut Delay, released)
        .await
        .unwrap()
}

/// Both pins looked like Rp in failed passthrough captures. Never report
/// the probe route as the attached pin or lose the packet that identifies it.
#[test]
fn passthrough_follows_the_first_checked_packet_on_either_cc() {
    use fusb302_pd::service::Outcome;

    for (cc, pin) in [([2, 3], 1), ([3, 2], 2)] {
        let chip = RefCell::new(Chip::new());
        chip.borrow_mut().passive_cc = Some(cc);
        simulate(async {
            let mut bus = Bus(&chip);
            let mut tap = passive_sniffer(&mut bus).await;
            assert_eq!(tap.cc_status(), cc);
            assert_eq!(tap.selected(), None);
            // No switching in the middle of traffic, no lock on activity alone.
            chip.borrow_mut().passive_cc = Some([0x42, 0x43]);
            tap.poll(&mut bus, true).await.unwrap();
            chip.borrow_mut().passive_cc = Some(cc);
            if pin == 1 {
                tap.poll(&mut bus, true).await.unwrap();
            }
            assert_eq!(tap.selected(), None);
            // SWITCHES0 must measure only the expected pin (DS Table 18).
            assert_eq!(snapshot(&mut bus).await.unwrap().values[1], pin << 2);
            // SOP Accept, including when the next switch is due.
            let accept = 0x01a3u16;
            assert!(!chip.borrow_mut().hear(To::Port, &accept.to_le_bytes()));
            let (Outcome::Packet(first), _) = tap.poll(&mut bus, true).await.unwrap() else {
                panic!("lost the first PD packet")
            };
            assert_eq!(first.header(), accept);
            assert_eq!(tap.selected(), Some(pin));
            tap.poll(&mut bus, true).await.unwrap();
            tap.check(&mut bus).await.unwrap();
            assert_eq!(tap.selected(), Some(pin));
            assert!(chip.borrow().sent.is_empty());
        });
    }
}

#[test]
fn passthrough_stops_on_transmit_evidence_during_cc_search() {
    use fusb302_pd::{service, sniffer::Error};

    let chip = RefCell::new(Chip::new());
    chip.borrow_mut().passive_cc = Some([3, 3]);
    simulate(async {
        let mut bus = Bus(&chip);
        let mut tap = passive_sniffer(&mut bus).await;
        chip.borrow_mut().events[1] = 1; // I_GCRCSENT
        assert_eq!(
            tap.poll(&mut bus, true).await,
            Err(Error::Rx(service::Error::UnexpectedTransmission))
        );
        assert_eq!(tap.flags()[1], 1);
        assert_eq!(tap.poll(&mut bus, true).await, Err(Error::Stopped));
    });
}

/// A short power loss restarts the meter, but the controller keeps its registers, and
/// the charger is already sending its offer.
#[test]
fn starts_from_leftover_registers_in_the_middle_of_a_message() {
    let chip = RefCell::new(Chip::new());
    simulate(async {
        let bus = || Bus(&chip);
        port::overhear(bus(), Some(1)).await.expect("leftover");
        chip.borrow_mut().covered = 5;
        let before = port::restore(bus(), &BOARD).await.expect("reset");
        let measured = pd_cc::diagnostic()
            .run(&mut bus(), &mut Delay, before)
            .await;
        let report = measured.expect("measurement");
        // VBUS is there on both, a level only on CC1.
        assert_eq!(report.status, [0x82, 0x80]);
        let setup = port::start(bus(), &BOARD, &report, 5_000, None).await;
        assert!(setup.is_ok(), "{setup:?}");
    });
}
