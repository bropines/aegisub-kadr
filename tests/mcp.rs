use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

#[test]
fn stdio_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name| dir.path().join(name);
    let source = include_str!("demo.ass");
    fs::write(path("kadr-source.ass"), source).unwrap();
    fs::write(
        path("kadr-context.json"),
        r#"{"revision":"demo","selection":[1],"time_ms":300,"frame_file":"kadr-frame.bmp"}"#,
    )
    .unwrap();
    image::RgbImage::from_pixel(32, 16, image::Rgb([200, 40, 10]))
        .save(path("kadr-frame.bmp"))
        .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_aegisub-kadr"))
        .arg("--bridge")
        .arg(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut id = 0;
    let mut rpc = |method: &str, params: Value| {
        let mut req = json!({"jsonrpc":"2.0","method":method,"params":params});
        let notify = method.starts_with("notifications/");
        if !notify {
            id += 1;
            req["id"] = json!(id);
        }
        writeln!(input, "{req}").unwrap();
        if notify {
            return Value::Null;
        }
        let reply: Value = serde_json::from_str(&output.next().unwrap().unwrap()).unwrap();
        assert_eq!(reply["id"], id, "{reply}");
        assert_eq!(reply["jsonrpc"], "2.0");
        assert!(reply["error"].is_null(), "{reply}");
        reply["result"].clone()
    };
    assert_eq!(
        rpc(
            "initialize",
            json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}})
        )["protocolVersion"],
        "2025-06-18"
    );
    rpc("notifications/initialized", json!({}));
    let list = rpc("tools/list", json!({}));
    let mut call = |name: &str, args: Value, fail: bool| {
        assert!(list["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == name));
        let res = rpc("tools/call", json!({"name":name,"arguments":args}));
        assert_eq!(res["isError"] == true, fail, "{name}: {res}");
        res["content"].clone()
    };
    call("project_pull", json!({}), false);
    call(
        "edit_find_replace",
        json!({"find":"Hello","replace":"Text"}),
        false,
    );
    call("timing_shift", json!({"offset_ms":50}), false);
    call("project_undo", json!({}), false);
    call("project_redo", json!({}), false);
    let page = call("ass_read", json!({}), false);
    let page: Value = serde_json::from_str(page[0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(page["lines"][0]["start_ms"], 50);
    assert_eq!(page["lines"][0]["segments"][0], "Text");
    call("qc_check", json!({}), false);
    call("project_discard", json!({}), false);
    call("project_redo", json!({}), true);
    let crop = call(
        "image_region",
        json!({"x":2,"y":3,"width":6,"height":4,"zoom":3}),
        false,
    );
    let scaled =
        image::load_from_memory(&STANDARD.decode(crop[1]["data"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!((scaled.width(), scaled.height()), (18, 12));
    call(
        "ass_info",
        json!({"fields":{"Title":"Kadr","PlayResX":1920}}),
        false,
    );
    call(
        "ass_info",
        json!({"fields":{"Title":"oops","WrapStyle":5}}),
        true,
    );
    call(
        "ass_layout",
        json!({"id":1,"x":100,"y":50,"scale_x":90}),
        false,
    );
    call(
        "ass_layout",
        json!({"id":1,"x":101,"y":51,"scale_y":75}),
        false,
    );
    call(
        "ass_edit",
        json!({"edits":[{"id":1,"effect":"FX","margin_l":20,"comment":true}]}),
        false,
    );
    call(
        "ass_block",
        json!({"x":5,"y":10,"width":120,"height":40,"start_ms":0,"end_ms":600}),
        false,
    );
    call(
        "ass_block",
        json!({"id":2,"x":6,"y":11,"width":150,"height":42,"color":"#f01020"}),
        false,
    );
    call(
        "ass_block",
        json!({"id":1,"x":6,"y":11,"width":150,"height":42}),
        true,
    );
    call("ass_reorder", json!({"ids":[2,1]}), false);
    call("ass_reorder", json!({"ids":[2,2]}), true);
    call("ass_delete", json!({"ids":[2,1]}), true);
    call("ass_delete", json!({"ids":[1]}), false);
    call("project_undo", json!({}), false);
    let page = call("ass_read", json!({}), false);
    let page: Value = serde_json::from_str(page[0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(page["script_info"]["Title"], "Kadr");
    assert_eq!(page["play_res_x"], 1920);
    assert!(page["lines"][0]["text"]
        .as_str()
        .unwrap()
        .contains("150 42"));
    assert_eq!(page["lines"][1]["comment"], true);
    assert_eq!(page["lines"][1]["effect"], "FX");
    let text = page["lines"][1]["text"].as_str().unwrap();
    assert_eq!(text.matches("KadrLayout").count(), 1);
    assert!(text.contains(r"\pos(101,51)") && text.ends_with(r"{\i1}Hello\Nworld{\i0}"));
    call("project_discard", json!({}), false);
    let frames = call("video_frames", json!({}), false);
    let img = frames
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["type"] == "image")
        .unwrap();
    assert_eq!(img["mimeType"], "image/jpeg");
    let jpeg = image::load_from_memory_with_format(
        &STANDARD.decode(img["data"].as_str().unwrap()).unwrap(),
        image::ImageFormat::Jpeg,
    )
    .unwrap()
    .to_rgb8();
    assert_eq!(jpeg.dimensions(), (32, 16));
    assert!(jpeg[(0, 0)][0] > 190 && jpeg[(0, 0)][2] < 20);
    call(
        "ass_style",
        json!({"name":"Title","base":"Default","fields":{"Fontsize":55}}),
        false,
    );
    call(
        "ass_edit",
        json!({"edits":[{"id":1,"segments":["test","test"]}]}),
        false,
    );
    call("project_undo", json!({}), false);
    let read = call("ass_read", json!({}), false);
    let page: Value = serde_json::from_str(read[0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(page["lines"][0]["segments"], json!(["Hello", "world"]));
    call(
        "ass_edit",
        json!({"edits":[{"id":1,"style":"Title","segments":["Привет,","мир"]}]}),
        false,
    );
    fs::write(path("kadr-source.ass"), source.replace("Hello", "Manual")).unwrap();
    assert!(call("project_publish", json!({}), true)[0]["text"]
        .as_str()
        .unwrap()
        .contains("Export changed"));
    assert!(!path("kadr-result.rev").exists() && !path("kadr-result.ass").exists());
    fs::write(path("kadr-source.ass"), source).unwrap();
    call("project_publish", json!({}), false);
    assert_eq!(fs::read_to_string(path("kadr-result.rev")).unwrap(), "demo");
    let result = fs::read_to_string(path("kadr-result.ass")).unwrap();
    assert!(result.contains("Style: Title,Arial,55,"));
    assert!(result.contains(r",Title,,0,0,0,,{\i1}Привет,\Nмир{\i0}"));
    drop(input);
    assert!(child.wait().unwrap().success());
}
