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
    let mut child = Command::new(env!("CARGO_BIN_EXE_kadr"))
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
