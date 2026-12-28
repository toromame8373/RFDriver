use rfdriver::{serve, ServerState, MOCK_TUNER_ID};
use rfdriver_core::protocol::{
    decode_event, encode_request, ControlEvent, ControlRequest, TsHello,
};
use rfdriver_core::types::{BroadcastSystem, Purpose};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

fn test_state() -> (std::sync::Arc<ServerState>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "rfdriver-it-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("rfdriver.ini"),
        "[RFDriver]\nControlPort=0\nTsPort=0\nLogToFile=0\n",
    )
    .unwrap();
    std::fs::write(dir.join("rfdriver-internal.json"), "{\"signal_interval_ms\":50}").unwrap();
    (ServerState::new(dir.clone()).unwrap(), dir)
}

#[test]
fn viewing_path_auth_tune_signal_ts_release() {
    let (state, dir) = test_state();
    let token = state.token.clone();
    let (control_port, ts_port) = serve(state).unwrap();

    // Unauthenticated request is rejected.
    let mut bad = TcpStream::connect(("127.0.0.1", control_port)).unwrap();
    writeln!(bad, "{}", encode_request(&ControlRequest::ListTuners)).unwrap();
    let mut bad_reader = BufReader::new(bad.try_clone().unwrap());
    let mut line = String::new();
    bad_reader.read_line(&mut line).unwrap();
    assert!(matches!(decode_event(&line).unwrap(), ControlEvent::Error { .. }));
    drop(bad);

    // Auth, list, tune.
    let mut control = TcpStream::connect(("127.0.0.1", control_port)).unwrap();
    control.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut reader = BufReader::new(control.try_clone().unwrap());
    let read_event = |reader: &mut BufReader<TcpStream>| -> ControlEvent {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        decode_event(&line).unwrap()
    };
    writeln!(control, "{}", encode_request(&ControlRequest::Auth { token: token.clone() })).unwrap();
    assert_eq!(read_event(&mut reader), ControlEvent::AuthOk);

    writeln!(control, "{}", encode_request(&ControlRequest::ListTuners)).unwrap();
    match read_event(&mut reader) {
        ControlEvent::Tuners { tuners } => {
            assert_eq!(tuners.len(), 1);
            assert_eq!(tuners[0].id, MOCK_TUNER_ID);
            assert!(!tuners[0].capability.systems.is_empty());
        }
        other => panic!("expected tuners, got {other:?}"),
    }

    writeln!(
        control,
        "{}",
        encode_request(&ControlRequest::Tune {
            tuner_id: None,
            system: BroadcastSystem::Terrestrial,
            frequency_hz: 473_142_857,
            bandwidth_hz: 6_000_000,
            purpose: Purpose::Viewing,
            priority: None,
        })
    )
    .unwrap();
    match read_event(&mut reader) {
        ControlEvent::Tuned { tuner_id, shared } => {
            assert_eq!(tuner_id, MOCK_TUNER_ID);
            assert!(!shared);
        }
        other => panic!("expected tuned, got {other:?}"),
    }

    // Signal event arrives periodically.
    match read_event(&mut reader) {
        ControlEvent::Signal { status } => {
            assert!(status.locked);
            assert_eq!(status.tuner_id, MOCK_TUNER_ID);
        }
        other => panic!("expected signal, got {other:?}"),
    }

    // TS on the separate connection: hello line, then dummy TS bytes.
    let mut ts = TcpStream::connect(("127.0.0.1", ts_port)).unwrap();
    ts.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    writeln!(
        ts,
        "{}",
        serde_json::to_string(&TsHello { token, tuner_id: MOCK_TUNER_ID.into() }).unwrap()
    )
    .unwrap();
    let mut buf = [0u8; 188 * 4];
    ts.read_exact(&mut buf).unwrap();
    for packet in buf.chunks(188) {
        assert_eq!(packet[0], 0x47, "TS sync byte");
    }
    drop(ts);

    // Release.
    writeln!(
        control,
        "{}",
        encode_request(&ControlRequest::Release { tuner_id: MOCK_TUNER_ID.into() })
    )
    .unwrap();
    // A queued signal event may arrive first; read until Released.
    loop {
        match read_event(&mut reader) {
            ControlEvent::Released { .. } => break,
            ControlEvent::Signal { .. } => continue,
            other => panic!("expected released, got {other:?}"),
        }
    }
    std::fs::remove_dir_all(&dir).ok();
}
