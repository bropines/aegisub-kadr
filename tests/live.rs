// Run only against an isolated Aegisub with tests/demo.ass and a 5-second test video.
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

#[test]
#[ignore = "requires isolated Aegisub with KADR_TEST_BRIDGE"]
fn live_editor() {
    let bridge = std::env::var("KADR_TEST_BRIDGE").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_aegisub-kadr"))
        .args(["--live", "--bridge", &bridge])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut id = 0;
    let mut call = |name: &str, args: Value| {
        id += 1;
        let req = json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}});
        writeln!(input, "{req}").unwrap();
        let reply: Value = serde_json::from_str(&output.next().unwrap().unwrap()).unwrap();
        assert_eq!(reply["id"], id);
        assert_ne!(reply["result"]["isError"], true, "{name}: {reply}");
        let content = &reply["result"]["content"];
        if name == "video_frames" {
            return content.clone();
        }
        serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap()
    };
    call("project_pull", json!({}));
    let original = call("ass_read", json!({}));
    assert_eq!(original["total"], 1);
    assert_eq!(original["lines"][0]["segments"], json!(["Hello", "world"]));
    assert!(call("subtitle_formats", json!({}))["read"]
        .as_str()
        .unwrap()
        .contains("*.srt"));
    for format in ["ass", "ssa", "srt", "ttxt", "txt"] {
        let export = call("subtitle_export", json!({"format":format}));
        assert!(
            export["text"].as_str().unwrap().contains("Hello"),
            "{format}"
        );
        if format != "txt" {
            let result = call(
                "subtitle_import",
                json!({"format":format,"text":export["text"]}),
            );
            assert!(result["imported"].as_u64().unwrap() > 0);
            assert!(call("ass_read", json!({}))["lines"]
                .to_string()
                .contains("Hello"));
            call("project_undo", json!({}));
        }
    }
    assert_eq!(call("ass_read", json!({})), original);
    assert_eq!(call("video_seek", json!({"time_ms":520}))["time_ms"], 520);
    call("project_preview", json!({"enabled":true}));
    call(
        "ass_layout",
        json!({"id":1,"x":180,"y":100,"scale_x":90,"scale_y":75}),
    );
    call(
        "ass_block",
        json!({"x":10,"y":20,"width":200,"height":120,"layer":3,"color":"#FF0000","start_ms":0,"end_ms":2000}),
    );
    call(
        "ass_block",
        json!({"id":2,"x":20,"y":30,"width":90,"height":70,"color":"#FF0000"}),
    );
    let crop = call(
        "image_region",
        json!({"time_ms":600,"mode":"ass","x":35,"y":50,"width":20,"height":20,"zoom":2}),
    );
    assert!(crop["center_rgb"][0].as_u64().unwrap() > 240, "{crop}");
    let images = call("video_frames", json!({"times_ms":[200,800],"mode":"both"}));
    let frames: Vec<_> = images
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["type"] == "image")
        .map(|v| {
            image::load_from_memory(&STANDARD.decode(v["data"].as_str().unwrap()).unwrap())
                .unwrap()
                .to_rgb8()
        })
        .collect();
    assert_eq!(frames.len(), 4);
    assert!(frames[0] != frames[1] && frames[0] != frames[2] && frames[2] != frames[3]);
    call("project_preview", json!({"enabled":false}));
    call("project_discard", json!({}));
    drop(input);
    assert!(child.wait().unwrap().success());
}
