//! Regression test for answer direction negotiation (JSEP 5.3.1).
//!
//! When answering an offer, the answer's direction must be the intersection of the local
//! transceiver direction and the reverse of the direction the remote offered:
//!
//! | remote offer | correct answer | before the fix |
//! | --- | --- | --- |
//! | `sendonly` (Element's hold) | `recvonly` | `sendrecv` |
//! | `inactive` | `inactive` | `inactive`, but the transceiver was irreversibly stopped |
//! | `sendrecv` (unhold) | `sendrecv` | `recvonly` — the transceiver never sent again |
//!
//! Stopping the transceiver on an inactive offer made hold permanent; `inactive` only
//! pauses the media flow, so a later offer must be able to resume it.

use rtc::peer_connection::configuration::media_engine::*;
use rtc::peer_connection::configuration::RTCConfigurationBuilder;
use rtc::peer_connection::sdp::RTCSessionDescription;
use rtc::peer_connection::RTCPeerConnectionBuilder;
use rtc::rtp_transceiver::rtp_sender::{
    RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters, RTCRtpEncodingParameters,
    RtpCodecKind,
};
use rtc::rtp_transceiver::RTCRtpTransceiverDirection;
use std::time::Instant;

const OFFER_TEMPLATE: &str = "v=0\r\n\
o=- 1 COUNTER IN IP4 127.0.0.1\r\n\
s=-\r\n\
t=0 0\r\n\
a=group:BUNDLE 0\r\n\
a=msid-semantic: WMS s\r\n\
m=audio 9 UDP/TLS/RTP/SAVPF 111 0 8 110 126\r\n\
c=IN IP4 0.0.0.0\r\n\
a=rtcp:9 IN IP4 0.0.0.0\r\n\
a=ice-ufrag:abcd\r\n\
a=ice-pwd:abcdefghijklmnopqrstuvwx\r\n\
a=ice-options:trickle\r\n\
a=fingerprint:sha-256 AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99\r\n\
a=setup:actpass\r\n\
a=mid:0\r\n\
a=DIRECTION\r\n\
a=msid:s t\r\n\
a=rtcp-mux\r\n\
a=rtpmap:111 opus/48000/2\r\n\
a=fmtp:111 minptime=10;useinbandfec=1\r\n\
a=rtpmap:0 PCMU/8000\r\n\
a=rtpmap:8 PCMA/8000\r\n\
a=rtpmap:110 telephone-event/48000\r\n\
a=rtpmap:126 telephone-event/8000\r\n\
a=ssrc:1111 cname:x\r\n\
a=ssrc:1111 msid:s t\r\n\
";

fn answerer() -> rtc::peer_connection::RTCPeerConnection {
    let mut media_engine = MediaEngine::default();
    for codec_parameters in [
        codec(MIME_TYPE_OPUS, 48000, 2, "minptime=10;useinbandfec=1", 111),
        codec(MIME_TYPE_PCMU, 8000, 0, "", 0),
        codec(MIME_TYPE_PCMA, 8000, 0, "", 8),
        codec(MIME_TYPE_TELEPHONE_EVENT, 8000, 0, "0-16", 126),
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

fn codec(
    mime: &str,
    clock_rate: u32,
    channels: u16,
    fmtp: &str,
    payload_type: u8,
) -> RTCRtpCodecParameters {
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

fn offer(direction: &str, counter: usize) -> RTCSessionDescription {
    RTCSessionDescription::offer(
        OFFER_TEMPLATE
            .replace("DIRECTION", direction)
            .replace("COUNTER", &counter.to_string()),
    )
    .unwrap()
}

fn answer_direction(answer: &RTCSessionDescription) -> String {
    answer
        .sdp
        .lines()
        .find(|line| line.starts_with("m=audio "))
        .and_then(|audio| {
            answer.sdp.lines().skip_while(|line| line != &audio).find(
                |line| {
                    line.starts_with("a=sendrecv")
                        || line.starts_with("a=sendonly")
                        || line.starts_with("a=recvonly")
                        || line.starts_with("a=inactive")
                },
            )
        })
        .unwrap_or("<no direction>")
        .trim()
        .to_owned()
}

#[test]
fn hold_unhold_negotiates_direction_intersection() {
    let mut pc = answerer();
    let now = Instant::now();

    // Initial sendrecv offer + a local track: answer sendrecv.
    pc.set_remote_description(now, offer("sendrecv", 1)).unwrap();
    let track = rtc::media_stream::MediaStreamTrack::new(
        "stream1".to_owned(),
        "track1".to_owned(),
        "label".to_owned(),
        RtpCodecKind::Audio,
        vec![RTCRtpEncodingParameters {
            rtp_coding_parameters: RTCRtpCodingParameters {
                ssrc: Some(4242),
                ..Default::default()
            },
            ..Default::default()
        }],
    );
    pc.add_track(track).unwrap();

    let answer = pc.create_answer(None).unwrap();
    assert_eq!(answer_direction(&answer), "a=sendrecv");
    pc.set_local_description(now, answer).unwrap();

    // Hold: a sendonly offer is answered recvonly — we receive only.
    pc.set_remote_description(now, offer("sendonly", 2)).unwrap();
    let answer = pc.create_answer(None).unwrap();
    assert_eq!(
        answer_direction(&answer),
        "a=recvonly",
        "sendonly offer must be answered recvonly:\n{}",
        answer.sdp
    );
    pc.set_local_description(now, answer).unwrap();

    // Hold with an explicit inactive offer is answered inactive...
    pc.set_remote_description(now, offer("inactive", 3)).unwrap();
    let answer = pc.create_answer(None).unwrap();
    assert_eq!(
        answer_direction(&answer),
        "a=inactive",
        "inactive offer must be answered inactive:\n{}",
        answer.sdp
    );
    pc.set_local_description(now, answer).unwrap();

    // ...but the transceiver must survive the inactive offer so that unhold works: a
    // later sendrecv offer is answered sendrecv again, not recvonly.
    pc.set_remote_description(now, offer("sendrecv", 4)).unwrap();
    let answer = pc.create_answer(None).unwrap();
    assert_eq!(
        answer_direction(&answer),
        "a=sendrecv",
        "unhold must restore sendrecv:\n{}",
        answer.sdp
    );
    pc.set_local_description(now, answer).unwrap();

    // The negotiated directions are reflected on the transceiver as well.
    let ids: Vec<_> = pc.get_transceivers().collect();
    let transceiver = pc.rtp_transceiver(ids[0]).unwrap();
    assert_eq!(transceiver.current_direction(), RTCRtpTransceiverDirection::Sendrecv);
}

#[test]
fn sendonly_offer_after_inactive_offer_is_answered_recvonly() {
    // Hold (inactive) followed directly by unhold, without an initial sendrecv answer.
    let mut pc = answerer();
    let now = Instant::now();

    pc.set_remote_description(now, offer("sendrecv", 1)).unwrap();
    let answer = pc.create_answer(None).unwrap();
    assert_eq!(answer_direction(&answer), "a=recvonly");
    pc.set_local_description(now, answer).unwrap();

    pc.set_remote_description(now, offer("inactive", 2)).unwrap();
    let answer = pc.create_answer(None).unwrap();
    assert_eq!(answer_direction(&answer), "a=inactive");
    pc.set_local_description(now, answer).unwrap();

    // A sendonly offer (the remote unholds and keeps sending) must be answered recvonly,
    // not inactive: an irreversibly stopped transceiver would answer inactive forever.
    pc.set_remote_description(now, offer("sendonly", 3)).unwrap();
    let answer = pc.create_answer(None).unwrap();
    assert_eq!(
        answer_direction(&answer),
        "a=recvonly",
        "inactive must not permanently stop the transceiver:\n{}",
        answer.sdp
    );
    pc.set_local_description(now, answer).unwrap();

    let ids: Vec<_> = pc.get_transceivers().collect();
    let transceiver = pc.rtp_transceiver(ids[0]).unwrap();
    assert_eq!(
        transceiver.current_direction(),
        RTCRtpTransceiverDirection::Recvonly
    );
    // stop() sets the direction to Inactive irreversibly; the local preference must be
    // untouched by an inactive offer.
    assert_eq!(
        transceiver.direction(),
        RTCRtpTransceiverDirection::Recvonly,
        "an inactive offer must not stop the transceiver"
    );
}

