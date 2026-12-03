//! Regression test for clock-rate-blind codec matching.
//!
//! A Chrome-style audio offer declares two DTMF variants, `telephone-event/48000` and
//! `telephone-event/8000`. The clock rate is part of an `a=rtpmap` declaration's identity
//! (RFC 8859), so answering `telephone-event/48000` with the payload type of a locally
//! registered `telephone-event/8000` is invalid: the answerer used to emit the same
//! `a=rtpmap:110 telephone-event/48000` line twice (one per offered variant, both mapped
//! onto the single supported 8000 Hz entry), which both duplicated the payload type and
//! dropped the 8000 Hz entry that G.711/G.722 DTMF needs.
//!
//! After the fix the offered variants are matched (or dropped) per clock rate:
//! only `telephone-event/8000` is answered, and it keeps the payload type the offerer
//! assigned to it.

use rtc::peer_connection::configuration::media_engine::*;
use rtc::peer_connection::configuration::RTCConfigurationBuilder;
use rtc::peer_connection::sdp::RTCSessionDescription;
use rtc::peer_connection::RTCPeerConnectionBuilder;
use rtc::rtp_transceiver::rtp_sender::{RTCRtpCodec, RTCRtpCodecParameters, RtpCodecKind};
use std::time::Instant;

fn codec(mime: &str, clock_rate: u32, channels: u16, fmtp: &str, payload_type: u8) -> RTCRtpCodecParameters {
    RTCRtpCodecParameters {
        rtp_codec: RTCRtpCodec {
            mime_type: mime.to_owned(),
            clock_rate,
            channels,
            sdp_fmtp_line: fmtp.to_owned(),
            rtcp_feedback: vec![],
        },
        payload_type,
    }
}

/// A Chrome-style offer: opus, red, G722, PCMU, PCMA, CN and telephone-event at both
/// 8000 Hz and 48000 Hz.
const OFFER: &str = "v=0\r\n\
o=- 1 2 IN IP4 127.0.0.1\r\n\
s=-\r\n\
t=0 0\r\n\
a=group:BUNDLE 0\r\n\
a=msid-semantic: WMS s\r\n\
m=audio 9 UDP/TLS/RTP/SAVPF 111 63 9 0 8 13 110 126\r\n\
c=IN IP4 0.0.0.0\r\n\
a=rtcp:9 IN IP4 0.0.0.0\r\n\
a=ice-ufrag:abcd\r\n\
a=ice-pwd:abcdefghijklmnopqrstuvwx\r\n\
a=ice-options:trickle\r\n\
a=fingerprint:sha-256 AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99\r\n\
a=setup:actpass\r\n\
a=mid:0\r\n\
a=sendrecv\r\n\
a=msid:s t\r\n\
a=rtcp-mux\r\n\
a=rtpmap:111 opus/48000/2\r\n\
a=rtcp-fb:111 transport-cc\r\n\
a=fmtp:111 minptime=10;useinbandfec=1\r\n\
a=rtpmap:63 red/48000/2\r\n\
a=fmtp:63 111/111\r\n\
a=rtpmap:9 G722/8000\r\n\
a=rtpmap:0 PCMU/8000\r\n\
a=rtpmap:8 PCMA/8000\r\n\
a=rtpmap:13 CN/8000\r\n\
a=rtpmap:110 telephone-event/48000\r\n\
a=rtpmap:126 telephone-event/8000\r\n\
a=ssrc:1111 cname:x\r\n\
a=ssrc:1111 msid:s t\r\n\
";

fn answerer() -> rtc::peer_connection::RTCPeerConnection {
    let mut media_engine = MediaEngine::default();
    // Only one telephone-event variant is registered: 8000 Hz. The offer also carries
    // 48000 Hz, which must not be matched onto this entry.
    for codec_parameters in [
        codec(MIME_TYPE_OPUS, 48000, 2, "minptime=10;useinbandfec=1", 111),
        codec(MIME_TYPE_G722, 8000, 0, "", 9),
        codec(MIME_TYPE_PCMU, 8000, 0, "", 0),
        codec(MIME_TYPE_PCMA, 8000, 0, "", 8),
        codec(MIME_TYPE_TELEPHONE_EVENT, 8000, 0, "0-16", 101),
    ] {
        media_engine
            .register_codec(codec_parameters, RtpCodecKind::Audio)
            .unwrap();
    }

    RTCPeerConnectionBuilder::new()
        .with_configuration(RTCConfigurationBuilder::new().build())
        .with_media_engine(media_engine)
        .build(Instant::now())
        .unwrap()
}

fn rtpmap_values(sdp: &str, needle: &str) -> Vec<String> {
    let prefix = "a=rtpmap:";
    sdp.lines()
        .filter_map(|line| line.strip_prefix(prefix))
        .filter(|line| line.contains(needle))
        .map(ToOwned::to_owned)
        .collect()
}

#[test]
fn telephone_event_clock_rate_is_respected_in_answer() {
    let mut pc = answerer();
    let now = Instant::now();

    pc.set_remote_description(
        now,
        RTCSessionDescription::offer(OFFER.to_owned()).unwrap(),
    )
    .unwrap();

    let answer = pc.create_answer(None).unwrap();

    // One DTMF entry only: the 8000 Hz variant, under the payload type the offerer
    // assigned to it.
    let telephone_event = rtpmap_values(&answer.sdp, "telephone-event");
    assert_eq!(
        telephone_event,
        vec!["126 telephone-event/8000".to_owned()],
        "answer must contain a single 8000 Hz telephone-event entry:\n{}",
        answer.sdp
    );

    // And no duplicate payload type anywhere in the m= line: the 48000 Hz variant must
    // be dropped, not answered with 126's payload type.
    let audio_line = answer
        .sdp
        .lines()
        .find(|line| line.starts_with("m=audio "))
        .unwrap();
    let formats: Vec<&str> = audio_line.split_whitespace().skip(3).collect();
    let mut unique = formats.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(
        unique.len(),
        formats.len(),
        "duplicate payload types in answer m= line: {formats:?}"
    );

    // G.722, whose DTMF needs the 8000 Hz entry, is still answered.
    assert!(
        formats.contains(&"9"),
        "G722 missing from answer m= line: {audio_line}"
    );
}

#[test]
fn both_telephone_event_clock_rates_are_answered_separately() {
    // Same offer, but this time the answerer supports both variants; each offered
    // payload type must keep its own clock rate.
    let mut media_engine = MediaEngine::default();
    for codec_parameters in [
        codec(MIME_TYPE_OPUS, 48000, 2, "minptime=10;useinbandfec=1", 111),
        codec(MIME_TYPE_PCMU, 8000, 0, "", 0),
        codec(MIME_TYPE_TELEPHONE_EVENT, 48000, 0, "0-16", 110),
        codec(MIME_TYPE_TELEPHONE_EVENT, 8000, 0, "0-16", 126),
    ] {
        media_engine
            .register_codec(codec_parameters, RtpCodecKind::Audio)
            .unwrap();
    }
    let mut pc = RTCPeerConnectionBuilder::new()
        .with_configuration(RTCConfigurationBuilder::new().build())
        .with_media_engine(media_engine)
        .build(Instant::now())
        .unwrap();

    let now = Instant::now();
    pc.set_remote_description(
        now,
        RTCSessionDescription::offer(OFFER.to_owned()).unwrap(),
    )
    .unwrap();

    let answer = pc.create_answer(None).unwrap();

    let telephone_event = rtpmap_values(&answer.sdp, "telephone-event");
    assert_eq!(
        telephone_event,
        vec![
            "110 telephone-event/48000".to_owned(),
            "126 telephone-event/8000".to_owned()
        ],
        "each offered clock rate must keep its own payload type:\n{}",
        answer.sdp
    );
}
