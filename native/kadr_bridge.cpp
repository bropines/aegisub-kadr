#include "ass_attachment.h"
#include "resolution_resampler.h"
#include "subtitle_format.h"
#include <cstdio>
#include <ctime>
#include <libaegisub/ass/uuencode.h>
#include <libaegisub/audio/provider.h>
#include <libaegisub/exception.h>
#include <libaegisub/path.h>
#include <wx/dialog.h>
#include <wx/fontenum.h>
#include <wx/imagjpeg.h>
// Compiled into Aegisub. Only the GUI thread accesses editor objects.
#include "ass_dialogue.h"
#include "ass_file.h"
#include "ass_info.h"
#include "ass_style.h"
#include "async_video_provider.h"
#include "dialog_progress.h"
#include "include/aegisub/context.h"
#include "include/aegisub/subtitles_provider.h"
#include "project.h"
#include "selection_controller.h"
#include "subs_controller.h"
#include "video_controller.h"
#include "video_frame.h"
#include "video_provider_dummy.h"
#include <chrono>
#include <filesystem>
#include <fstream>
#include <libaegisub/color.h>
#include <nlohmann/json.hpp>
#include <sstream>
#include <wx/base64.h>
#include <wx/frame.h>
#include <wx/mstream.h>
#include <wx/statbmp.h>
#include <wx/timer.h>
#include <wx/utils.h>
#include <wx/weakref.h>

#include <cstdlib>
#include <cstring>
using Json = nlohmann::json;
#include "studio_host.h"
#ifdef _WIN32
#include "auto4_base.h"
#include "options.h"
#include <wx/filedlg.h>
#endif
bool KadrHosted() {
#ifdef _WIN32
  return studioOwner() != nullptr;
#else
  return false;
#endif
}
namespace {
namespace fs = std::filesystem;
using namespace std::chrono;
void check(bool ok, const char *why) {
  if (!ok)
    throw std::runtime_error(why);
}

static std::string base64Bytes(const void *src, size_t length) {
  std::string result(wxBase64EncodedSize(length), '\0');
  check(wxBase64Encode(result.data(), result.size(), src, length) ==
            result.size(),
        "Base64 encoding failed");
  return result;
}

static void appendImage(Json &items, wxImage img, int quality = 0) {
  if (quality)
    img.SetOption(wxIMAGE_OPTION_QUALITY, quality);
  wxMemoryOutputStream out;
  check(img.SaveFile(out, wxBITMAP_TYPE_JPEG), "Cannot encode frame");
  items.push_back({{"type", "image"}, {"mimeType", "image/jpeg"}});
  items.back()["data"] =
      base64Bytes(out.GetOutputStreamBuffer()->GetBufferStart(), out.GetSize());
}

struct Bridge final : wxTimer {
#ifdef _WIN32
  StudioHost host;
#endif
  Json convert(const Json &q, bool importing) {
    auto &args = q.at("args");
    std::string ext = args.at("format");
    check(ext == "ass" || ext == "ssa" || ext == "srt" || ext == "ttxt" ||
              (!importing && ext == "txt"),
          "Unsupported subtitle format");
    auto path = dir / (q.at("id").get<std::string>() + "." + ext);
    check(!fs::exists(path), "Temporary path occupied");
    struct Cleanup {
      fs::path file;
      ~Cleanup() {
        std::error_code ec;
        fs::remove(file, ec);
      }
    } cleanup{path};
    agi::fs::path filename(path);
    AssFile draft;
    if (importing) {
      auto text = args.at("text").get<std::string>();
      std::ofstream out(path, std::ios::binary);
      out << text;
      out.close();
      check(bool(out), "Cannot stage import");
      auto reader = SubtitleFormat::GetReader(filename, "UTF-8");
      check(reader, "Missing subtitle reader");
      reader->ReadFile(&draft, filename, c->project->Timecodes(), "UTF-8");
      check(!draft.Events.empty() && draft.Extradata.empty() &&
                draft.Attachments.empty(),
            "Empty input or contains attachments/extra data. Open in editor "
            "instead.");
      for (auto &line : draft.Events)
        check(line.ExtradataIds.get().empty(), "Unexpected extra data");
      return {{"doc", snapshot(draft)}};
    }
    parse(q, draft);
    draft.Extradata = c->ass->Extradata;
    draft.Attachments = c->ass->Attachments;
    auto writer = SubtitleFormat::GetWriter(filename);
    check(writer, "Missing subtitle writer");
    writer->WriteFile(&draft, filename, c->project->Timecodes(), "UTF-8");
    std::ifstream in(path, std::ios::binary);
    check(bool(in), "Export failed");
    std::ostringstream data;
    data << in.rdbuf();
    return {{"text", data.str()},
            {"format", ext},
            {"may_lose_formatting", ext != "ass"}};
  }
  agi::Context *c;
  fs::path dir;
  std::string source, revision, video, audio, subtitle;
  std::string script() {
    auto file = c->subsController->Filename();
    return file.is_absolute() ? file.string() : "";
  }
  std::string soundtrack() { return c->project->AudioName().string(); }
  bool sameFiles() {
    return subtitle == script() && audio == soundtrack() &&
           video == c->project->VideoName().string();
  }
  std::vector<int> ids;
  std::unique_ptr<DialogProgress> progress;
  std::unique_ptr<SubtitlesProvider> renderer;
  std::unique_ptr<SubtitlesProvider> agentPreview;
  wxWeakRef<wxFrame> window;
  wxStaticBitmap *view = nullptr;
  int last = -1;
  bool busy = false;
  bool playerNeedsCheck = true;
  agi::signal::Connection onCommit;
  steady_clock::time_point activeUntil{};
  Bridge(agi::Context *c, fs::path dir)
      : c(c), dir(dir), onCommit(c->ass->AddCommitListener([this] {
          playerNeedsCheck = true;
#ifdef _WIN32
          if (!busy && host.owner)
            SetPropW(host.owner, L"Kadr.Update", reinterpret_cast<HANDLE>(1));
#endif
        })) {
    if (!wxImage::FindHandler(wxBITMAP_TYPE_JPEG))
      wxImage::AddHandler(new wxJPEGHandler);
#ifdef _WIN32
    host.init(c->parent);
#endif
    Start(50);
  }
  ~Bridge() {
    Stop();
    close();
  }
  void close() {
    agentPreview.reset();
#ifdef _WIN32
    if (host.owner)
      RemovePropW(host.owner, L"Kadr.Draft");
#endif
    if (window)
      window->Destroy();
    window = nullptr;
    last = -1;
  }

  std::string snapshot(AssFile &file) {
    std::string s = "[Script Info]\n";
    for (auto &i : file.Info)
      s += i.GetEntryData() + "\n";
    s += "\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, "
         "SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, "
         "StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, "
         "Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n";
    for (auto &i : file.Styles)
      s += i.GetEntryData() + "\n";
    s += "\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, "
         "MarginR, MarginV, Effect, Text\n";
    for (auto &i : file.Events)
      s += i.GetEntryData() + "\n";
    return s;
  }
  std::vector<int> keys() {
    std::vector<int> result;
    for (auto &i : c->ass->Events)
      result.push_back(i.Id);
    return result;
  }
  Json pull(const Json &q) {
    auto id = q.at("id").get<std::string>();
    if (!revision.empty() && source == snapshot(*c->ass) && ids == keys() &&
        sameFiles())
      id = revision;
    else
      close();
    revision = id;
    source = snapshot(*c->ass);
    ids = keys();
    playerNeedsCheck = false;
    video = c->project->VideoName().string();
    audio = soundtrack();
    subtitle = script();
    Json meta = {{"subtitle", subtitle},
                 {"audio", audio},
                 {"modified", c->subsController->IsModified()},
                 {"revision", id},
                 {"video", video},
                 {"selection", Json::array()}};
    int n = 0;
    for (auto &i : c->ass->Events) {
      ++n;
      if (c->selectionController->GetSelectedSet().count(&i))
        meta["selection"].push_back(n);
      if (c->selectionController->GetActiveLine() == &i)
        meta["active"] = n;
    }
    if (c->project->VideoProvider())
      meta["time_ms"] =
          c->videoController->TimeAtFrame(c->videoController->GetFrameN());
#ifdef _WIN32
    bool studio = host.owner && q.value("studio", uint64_t(0)) ==
                                    reinterpret_cast<uintptr_t>(host.owner);
    host.describe(c, meta, studio);
    if (studio) {
      auto &scripts = meta["scripts"] = Json::array();
      auto collect = [&](Automation4::ScriptManager *manager, bool global) {
        if (!manager)
          return;
        for (auto &script : manager->GetScripts()) {
          scripts.push_back({{"name", script->GetName()},
                             {"description", script->GetDescription()},
                             {"author", script->GetAuthor()},
                             {"version", script->GetVersion()},
                             {"file", script->GetPrettyFilename().string()},
                             {"loaded", script->GetLoadedState()},
                             { "global",
                               global }});
        }
      };
      collect(c->local_scripts.get(), false);
      collect(config::global_scripts, true);
      auto &entries = meta["attachments"] = Json::array();
      for (auto &item : c->ass->Attachments)
        entries.push_back({{"name", item.GetFileName()},
                           {"size", item.GetSize()},
                           { "font",
                             item.Group() == AssEntryGroup::FONT }});
      if (auto provider = c->project->VideoProvider())
        meta["media"] = {{"width", provider->GetWidth()},
                         {"height", provider->GetHeight()},
                         {"frames", provider->GetFrameCount()},
                         {"decoder", provider->GetDecoderName()},
                         { "keys",
                           c->project->Keyframes().size() }};
    }
#endif
    return {{"snapshot", meta}, {"doc", source}};
  }
  void parse(const Json &q, AssFile &draft) {
    std::istringstream input(q.at("doc").get<std::string>());
    std::string line;
    int section = 0;
    size_t count = 0;
    while (std::getline(input, line)) {
      if (line.empty())
        continue;
      if (line == "[Script Info]") {
        section = 1;
        continue;
      }
      if (line == "[V4+ Styles]") {
        section = 2;
        continue;
      }
      if (line == "[Events]") {
        section = 3;
        continue;
      }
      if (section == 1) {
        auto pos = line.find(':');
        check(pos != std::string::npos, "Invalid Script Info");
        auto v = line.substr(pos + 1);
        v.erase(0, v.find_first_not_of(' '));
        draft.Info.emplace_back(line.substr(0, pos), v);
      } else if (line.find("Format: ") == 0)
        continue;
      else if (section == 2 && line.find("Style: ") == 0)
        draft.Styles.push_back(*new AssStyle(line));
      else if (section == 3 &&
               (line.find("Dialogue: ") == 0 || line.find("Comment: ") == 0)) {
        auto row = std::make_unique<AssDialogue>(line);
        auto from = q.at("origin").at(count++).get<size_t>();
        if (from)
          row->Id = ids.at(from - 1);
        draft.Events.push_back(*row.release());
      } else
        throw std::runtime_error("Malformed ASS");
    }
    check(count && count == q.at("origin").size(), "Invalid event count");
  }
  void ensureRenderer() {
    if (!renderer) {
      progress = std::make_unique<DialogProgress>(c->parent);
      renderer = SubtitlesProviderFactory::GetProvider(progress.get());
      check(bool(renderer), "Missing subtitle renderer");
    }
  }
  void load(const Json &q) {
    ensureRenderer();
    AssFile draft;
    parse(q, draft);
    renderer->LoadSubtitles(&draft);
  }
  wxImage render(const VideoFrame &raw, int n) {
    // Render at video resolution on a private copy. Compositing first preserves
    // borders, opacity, positioning and animation in the subtitle renderer.
    VideoFrame copy = raw;
    renderer->DrawSubtitles(copy, c->videoController->TimeAtFrame(n) / 1000.);
    return GetImage(copy);
  }
  wxImage frame(int n, bool draw, bool live = false) {
    auto f = c->project->VideoProvider()->GetFrame(
        n, c->videoController->TimeAtFrame(n), !live);
    check(bool(f), "Cannot decode frame");
    return draw ? render(*f, n) : GetImage(*f);
  }
  void refresh() {
    int n = c->videoController->GetFrameN();
    if (last == n)
      return;
    auto img = frame(n, true);
    if (!window) {
      window = new wxFrame(c->parent, wxID_ANY, "Kadr - draft");
      view = new wxStaticBitmap(window, wxID_ANY, wxBitmap(img));
    } else
      view->SetBitmap(wxBitmap(img));
    window->SetClientSize(img.GetSize());
    window->Show();
    last = n;
  }
  Json run(const Json &q) {
    auto op = q.at("op").get<std::string>();
    auto &a = q.at("args");
    if (op == "subtitle_formats")
      return {{"read", SubtitleFormat::GetWildcards(0)},
              {"write", SubtitleFormat::GetWildcards(1)}};
    // Snapshot reads do not modify the editor.
    if (op == "project_pull")
      return pull(q);
    check(!revision.empty() && q.at("revision") == revision && sameFiles(),
          "Project changed. Pull again.");
    // Commits (including undo, redo and file replacement) invalidate the
    // read-only player shortcut. Mutations always perform full validation.
    if (op != "video_player" || playerNeedsCheck) {
      check(source == snapshot(*c->ass) && ids == keys(),
            "Project changed. Pull again.");
      playerNeedsCheck = false;
    }
#ifdef _WIN32
    if (op == "studio_script") {
      check(host.owner && q.value("studio", uint64_t(0)) ==
                              reinterpret_cast<uintptr_t>(host.owner),
            "Studio only");
      auto local = c->local_scripts.get();
      auto global = config::global_scripts;
      check(local && global, "Automation unavailable");
      auto action = a.at("action").get<std::string>();
      if (action == "add") {
        // Only accept the user's file choice. Never load code from an RPC path.
        wxFileDialog dialog(
            c->parent, wxString::FromUTF8("Выберите доверенный скрипт"), "", "",
            wxString::FromUTF8(Automation4::ScriptFactory::GetWildcardStr()),
            wxFD_OPEN | wxFD_FILE_MUST_EXIST);
        if (dialog.ShowModal() == wxID_OK) {
          agi::fs::path file(dialog.GetPath().wx_str());
          auto duplicate = [&](Automation4::ScriptManager *mgr) {
            for (auto &s : mgr->GetScripts())
              if (s->GetFilename() == file)
                return true;
            return false;
          };
          check(!duplicate(local) && !duplicate(global),
                "Script already loaded");
          auto script = Automation4::ScriptFactory::CreateFromFile(file, true);
          check(bool(script), "Unsupported script type");
          local->Add(std::move(script));
        }
      } else {
        bool automatic = a.at("global").get<bool>();
        Automation4::ScriptManager *mgr = automatic ? global : local;
        auto script = mgr->GetScripts().at(a.at("index").get<size_t>()).get();
        check(script->GetPrettyFilename().string() ==
                  a.at("file").get<std::string>(),
              "Script list changed");
        if (action == "reload")
          mgr->Reload(script);
        else if (action == "remove" && !automatic)
          local->Remove(script);
        else
          throw std::runtime_error("Invalid action");
      }
      return {{ "ok", true }};
    }
    if (op == "studio_media") {
      check(host.owner && q.value("studio", uint64_t(0)) ==
                              reinterpret_cast<uintptr_t>(host.owner),
            "Studio only");
      auto action = a.at("action").get<std::string>();
      auto &project = *c->project;
      if (action == "dummy") {
        int width = a.at("width").get<int>(),
            height = a.at("height").get<int>();
        int fps = a.at("fps").get<int>(), seconds = a.at("seconds").get<int>();
        auto rgb = a.at("rgb").get<std::vector<unsigned>>();
        check(width >= 16 && width <= 4096 && height >= 16 && height <= 4096 &&
                  fps >= 1 && fps <= 120 && seconds > 0 && seconds <= 7200 &&
                  rgb.size() == 3 &&
                  *std::max_element(rgb.begin(), rgb.end()) < 256,
              "Unsupported placeholder settings");
        auto path = DummyVideoProvider::MakeFilename(
            std::to_string(fps), fps * seconds, width, height,
            agi::Color(rgb[0], rgb[1], rgb[2]), a.value("pattern", false));
        project.LoadVideo(path);
        check(project.VideoProvider() && project.VideoName().string() == path,
              "Placeholder creation cancelled");
      } else {
        auto path = fs::u8path(a.at("path").get<std::string>());
        check(path.is_absolute() && fs::is_regular_file(path),
              "Choose a local file");
        if (action == "timecode/open")
          project.LoadTimecodes(agi::fs::path(path.wstring()));
        else if (action == "keyframe/open")
          project.LoadKeyframes(agi::fs::path(path.wstring()));
        else
          throw std::runtime_error("Unknown media operation");
      }
      return {{ "ok", true }};
    }
    if (op == "studio_resample") {
      check(host.owner && q.value("studio", uint64_t(0)) ==
                              reinterpret_cast<uintptr_t>(host.owner),
            "Studio only");
      ResampleSettings settings;
      c->ass->GetResolution(settings.source_x, settings.source_y);
      settings.dest_x = a.at("width").get<int>();
      settings.dest_y = a.at("height").get<int>();
      check(settings.source_x > 0 && settings.source_y > 0 &&
                settings.dest_x > 0 && settings.dest_y > 0 &&
                settings.dest_x <= 32768 && settings.dest_y <= 32768,
            "Unsupported resolution");
      settings.ar_mode = a.value("stretch", false) ? ResampleARMode::Stretch
                                                   : ResampleARMode::AddBorder;
      ResampleResolution(c->ass.get(), settings);
      return {{ "ok", true }};
    }
    if (op == "studio_attachment") {
      check(host.owner && q.value("studio", uint64_t(0)) ==
                              reinterpret_cast<uintptr_t>(host.owner),
            "Studio only");
      auto action = a.at("action").get<std::string>();
      auto &entries = c->ass->Attachments;
      if (action == "add") {
        auto path = fs::u8path(a.at("path").get<std::string>());
        check(path.is_absolute() && fs::is_regular_file(path) &&
                  fs::file_size(path) &&
                  fs::file_size(path) <= 16 * 1024 * 1024,
              "Select a nonempty file up to 16 MiB");
        auto ext = path.extension().string();
        std::transform(ext.begin(), ext.end(), ext.begin(),
                       [](unsigned char ch) { return std::tolower(ch); });
        bool font =
            ext == ".ttf" || ext == ".otf" || ext == ".ttc" || ext == ".pfb";
        check(font || ext == ".png" || ext == ".jpg" || ext == ".jpeg" ||
                  ext == ".bmp" || ext == ".gif",
              "Unsupported attachment");
        entries.emplace_back(agi::fs::path(path.wstring()),
                             font ? AssEntryGroup::FONT
                                  : AssEntryGroup::GRAPHIC);
      } else {
        auto index = a.at("index").get<size_t>();
        auto &item = entries.at(index);
        check(item.GetFileName() == a.at("name").get<std::string>() &&
                  item.GetSize() == a.at("size").get<size_t>(),
              "Attachments changed. Refresh first.");
        if (action == "extract") {
          auto const &data = item.GetEntryData();
          auto split = data.find('\n');
          check(split != std::string::npos && data.size() <= 24 * 1024 * 1024,
                "Invalid or oversized attachment");
          auto bytes = agi::ass::UUDecode(std::span(data).subspan(split + 1));
          return {
              { "data",
                wxBase64Encode(bytes.data(), bytes.size()).ToStdString() }};
        }
        check(action == "remove", "Unsupported operation");
        entries.erase(entries.begin() + index);
      }
      c->ass->Commit("Studio attachment", AssFile::COMMIT_ATTACHMENT);
      return {{ "ok", true }};
    }
#endif
    if (op == "editor_undo" || op == "editor_redo") {
      auto &subs = *c->subsController;
      if (op == "editor_undo") {
        check(!subs.IsUndoStackEmpty(), "Nothing to undo");
        subs.Undo();
      } else {
        check(!subs.IsRedoStackEmpty(), "Nothing to redo");
        subs.Redo();
      }
      revision.clear();
      return pull(q);
    }
    if (op == "audio_waveform") {
      auto p = c->project->AudioProvider();
      check(p, "No audio open");
      auto mono = agi::CreateMonoDownmixAudioProvider(p);
      int bins = std::clamp(a.value("bins", 1600), 32, 8192);
      int64_t total = p->GetNumSampleFrames();
      check(total > 0 && p->GetSampleRate() > 0, "Empty audio");
      int64_t ready = p->GetDecodedSampleFrames();
      std::vector<int16_t> buf(256);
      Json peaks = Json::array();
      for (int i = 0; i < bins; ++i) {
        auto first = i * total / bins;
        int n = (int)std::clamp<int64_t>(
            std::min(ready, (i + 1) * total / bins) - first, 0, buf.size());
        int peak = 0;
        if (n > 0) {
          mono->GetAudio(buf.data(), first, n);
          for (int k = 0; k < n; ++k)
            peak = std::max(peak, std::abs((int)buf[k]));
        }
        peaks.push_back(peak);
      }
      return {{"peaks", peaks},
              {"duration_ms", total * 1000 / p->GetSampleRate()},
              {"complete", ready >= total}};
    }
    if (op == "project_new" || op == "project_close" || op == "project_open" ||
        op == "video_open" || op == "audio_open" || op == "project_save" ||
        op == "project_save_as") {
      auto &subs = *c->subsController;
      auto &project = *c->project;
      if (op == "project_new" || op == "project_close" || op == "project_open")
        check(!subs.IsModified(),
              "Unsaved editor changes. Save before replacing the document.");
      if (op == "project_new" || op == "project_close") {
        if (op == "project_close") {
          if (project.AudioProvider())
            project.CloseAudio();
          if (project.VideoProvider())
            project.CloseVideo();
          if (project.CanCloseTimecodes())
            project.CloseTimecodes();
          if (project.CanCloseKeyframes())
            project.CloseKeyframes();
        }
        subs.Close();
        c->path->SetToken("?script", "");
        auto line = &*c->ass->Events.begin();
        c->selectionController->SetSelectionAndActive({line}, line);
      } else {
        auto raw =
            op == "project_save" ? subtitle : a.at("path").get<std::string>();
        check(raw.find('\0') == std::string::npos, "Invalid path");
        auto path = fs::u8path(raw).lexically_normal();
        check(path.is_absolute(), "Absolute path required. Use project_save_as "
                                  "for untitled documents.");
        agi::fs::path file(path);
        auto ext = file.extension().string();
        std::transform(ext.begin(), ext.end(), ext.begin(),
                       [](unsigned char ch) { return std::tolower(ch); });
        if (op == "project_save_as" || op == "project_save") {
          check(ext == ".ass" ||
                    (op == "project_save" && (ext == ".srt" || ext == ".ssa") &&
                     subs.CanSave()),
                "Use project_save_as with a new .ass file to preserve "
                "formatting.");
          if (op == "project_save_as")
            check(!fs::exists(fs::symlink_status(path)),
                  "Destination exists. Choose a new .ass path.");
          check(fs::is_directory(path.parent_path()),
                "Missing output directory");
          subs.Save(file, "UTF-8");
        } else {
          check(fs::is_regular_file(path),
                "File missing or not a regular file");
          if (op == "project_open") {
            check(ext == ".ass" || ext == ".ssa" || ext == ".srt" ||
                      ext == ".ttxt",
                  "Expected ASS, SSA, SRT or TTXT");
            project.LoadSubtitles(file, a.value("charset", std::string("UTF-8")), false);
            check(script() == file.string() && ids != keys(),
                  "Subtitle load failed or cancelled");
          } else if (op == "video_open") {
            project.LoadVideo(file);
            check(project.VideoProvider() && project.VideoName() == file,
                  "Video load failed or cancelled");
          } else {
            project.LoadAudio(file);
            check(project.AudioProvider() && project.AudioName() == file,
                  "Audio load failed or cancelled");
          }
        }
      }
      revision.clear();
      return pull(q);
    }
    if (op == "audio_export") {
      auto p = c->project->AudioProvider();
      check(p, "No audio. Use audio_open first.");
      auto mono = agi::CreateMonoDownmixAudioProvider(p);
      int64_t rate = p->GetSampleRate(), start = a.at("offset").get<int64_t>();
      check(rate > 0 && rate <= 768000, "Invalid sample rate");
      int64_t total = p->GetNumSampleFrames() * 16000 / rate;
      int64_t end = std::min(total, a.value("stop", total));
      check(start >= 0 && start < end && end - start <= 2147483629,
            "Invalid WAV range or too large. Export a shorter segment.");
      auto stop = std::min(end, start + 16000 * 15);
      auto first = start * rate / 16000, last = (stop * rate + 15999) / 16000;
      check(last <= p->GetDecodedSampleFrames(),
            "Audio still decoding. Retry when indexing finishes.");
      std::vector<int16_t> buf(last - first);
      mono->GetAudio(buf.data(), first, last - first);
      std::vector<unsigned char> data;
      data.reserve((stop - start) * 2);
      for (auto i = start; i < stop; ++i) {
        // Integrate source samples over each output interval, including
        // fractional edges.
        int64_t sum = 0;
        for (auto pos = i * rate; pos < (i + 1) * rate;) {
          auto next = std::min((i + 1) * rate, (pos / 16000 + 1) * 16000);
          sum += buf[pos / 16000 - first] * (next - pos);
          pos = next;
        }
        uint16_t sample = static_cast<int16_t>(sum / rate);
        data.push_back(sample & 255);
        data.push_back(sample >> 8);
      }
      return {{"end", end}, {"pcm", base64Bytes(data.data(), data.size())}};
    }
    if (op == "video_timeline") {
      auto p = c->project->VideoProvider();
      check(p, "No video open");
      int start = a.value("offset", 0), limit = a.value("limit", 1000),
          count = p->GetFrameCount();
      check(start >= 0 && start < count && limit > 0 && limit <= 10000,
            "Invalid frame range");
      Json times = Json::array(), keys = Json::array();
      int stop = start + std::min(limit, count - start);
      for (int n = start; n < stop; ++n)
        times.push_back(c->videoController->TimeAtFrame(n));
      for (int n : c->project->Keyframes())
        if (n >= start && n < stop)
          keys.push_back(n);
      return {{"frame_count", count},
              {"offset", start},
              {"keyframes", keys},
              {"timecodes_ms", times}};
    }
    if (op == "audio_silence") {
      auto p = c->project->AudioProvider();
      check(p, "No audio open");
      auto mono = agi::CreateMonoDownmixAudioProvider(p);
      int64_t rate = p->GetSampleRate(), start = a.value("start_ms", 0),
              end = a.value("end_ms", 0);
      int threshold = a.value("threshold", 250), minms = a.value("min_ms", 150);
      check(rate > 0 && start >= 0 && end > start && end - start <= 60000 &&
                threshold >= 0 && threshold <= 32767 && minms > 0,
            "Invalid audio range or threshold");
      check(end * rate / 1000 <= p->GetNumSampleFrames(),
            "Audio range outside track");
      std::vector<int16_t> buf(rate / 50 + 2);
      Json spans = Json::array();
      int64_t first = -1;
      for (int64_t ms = start; ms < end; ms += 20) {
        auto to = std::min(ms + 20, end);
        auto count = to * rate / 1000 - ms * rate / 1000;
        mono->GetAudio(buf.data(), ms * rate / 1000, count);
        bool silent = std::all_of(buf.begin(), buf.begin() + count, [&](int x) {
          return std::abs(x) <= threshold;
        });
        if (silent && first < 0)
          first = ms;
        if (first >= 0 && (!silent || to == end)) {
          auto last = silent ? to : ms;
          if (last - first >= minms)
            spans.push_back({first, last});
          first = -1;
        }
      }
      return {{"silences", spans}, {"resolution_ms", 20}};
    }
    if (op == "font_list") {
      auto faces = wxFontEnumerator::GetFacenames();
      Json fonts = Json::array();
      auto filter =
          wxString::FromUTF8(a.value("contains", std::string{})).Lower();
      for (auto &face : faces)
        if (filter.empty() || face.Lower().Contains(filter))
          fonts.push_back(face.ToStdString(wxConvUTF8));
      return {{"fonts", fonts}};
    }
    if (op == "project_select") {
      Selection sel;
      AssDialogue *active = nullptr;
      size_t n = 0;
      auto requested = a.at("ids").get<std::set<size_t>>();
      for (auto &row : c->ass->Events)
        if (requested.count(++n)) {
          sel.insert(&row);
          if (!active)
            active = &row;
        }
      check(active && sel.size() == requested.size(), "Invalid source row IDs");
      c->selectionController->SetSelectionAndActive(std::move(sel), active);
      return {{"selection", requested}};
    }
    if (op == "subtitle_import" || op == "subtitle_export")
      return convert(q, op == "subtitle_import");
    if (op == "project_publish") {
      AssFile draft;
      parse(q, draft);
      Selection selected;
      AssDialogue *active = nullptr;
      std::set<int> selectedIds;
      for (auto *i : c->selectionController->GetSelectedSet())
        selectedIds.insert(i->Id);
      auto old = c->selectionController->GetActiveLine();
      int index = 0;
      for (auto &i : draft.Events) {
        i.Row = index++;
        if (selectedIds.count(i.Id))
          selected.insert(&i);
        if (old && i.Id == old->Id)
          active = &i;
      }
      if (!active)
        active = selected.empty() ? &draft.Events.front() : *selected.begin();
      selected.insert(active);
      close();
      c->ass->Info.swap(draft.Info);
      c->ass->Styles.swap(draft.Styles);
      c->ass->Events.swap(draft.Events);
      c->selectionController->SetSelectionAndActive(std::move(selected),
                                                    active);
      c->ass->Commit("Kadr",
                     AssFile::COMMIT_SCRIPTINFO | AssFile::COMMIT_STYLES |
                         AssFile::COMMIT_DIAG_ADDREM |
                         AssFile::COMMIT_DIAG_FULL | AssFile::COMMIT_ORDER);
      std::fprintf(stderr, "[%lld] Kadr publish completed (%d events)\n",
                   (long long)std::time(nullptr), index);
      std::fflush(stderr);
      revision.clear();
      return {{"applied", true}};
    }
    auto provider = c->project->VideoProvider();
    check(provider, "No video open");
    auto &vc = *c->videoController;
    if (op == "video_player") {
      auto action = a.value("action", std::string("status"));
      activeUntil = steady_clock::now() + milliseconds(450);
      if (GetInterval() != 12)
        Start(12);
      int count = provider->GetFrameCount();
      if (action == "play") {
        if (!vc.IsPlaying())
          vc.Play();
      } else if (action == "pause")
        vc.Stop();
      else if (action == "line")
        vc.PlayLine();
      else if (action == "step") {
        vc.Stop();
        vc.JumpToFrame(std::clamp(
            vc.GetFrameN() + std::clamp(a.value("frames", 1), -100, 100), 0,
            count - 1));
      } else if (action == "seek") {
        vc.Stop();
        vc.JumpToFrame(
            std::clamp(vc.FrameAtTime(std::max(0, a.at("time_ms").get<int>())),
                       0, count - 1));
      } else
        check(action == "status", "Unknown player action");
      int n = vc.GetFrameN();
      int t = vc.TimeAtFrame(n);
      Json meta = {{"playing", vc.IsPlaying()},
                   {"time_ms", t},
                   {"frame", n},
                   {"next_ms", vc.TimeAtFrame(n + 1)},
                   {"duration_ms", vc.TimeAtFrame(count)},
                   {"frames", count}};
      bool shared = false;
#ifdef _WIN32
      if (host.owner && a.value("image", false) &&
          q.value("studio", uint64_t(0)) ==
              reinterpret_cast<uintptr_t>(host.owner)) {
        bool visual = a.contains("visual") && !agentPreview;
        auto f = provider->GetFrame(n, t, visual || static_cast<bool>(agentPreview));
        if (f && visual) {
          auto const &edit = a.at("visual");
          auto id = edit.at("id").get<size_t>();
          AssFile draft;
          draft.Info = c->ass->Info;
          for (auto &st : c->ass->Styles)
            draft.Styles.push_back(*new AssStyle(st));
          size_t i = 0;
          for (auto &line : c->ass->Events) {
            ++i;
            if (i != id && (line.Start > t || line.End <= t)) continue;
            auto d = std::make_unique<AssDialogue>(line);
            if (i == id) d->Text = edit.at("text").get<std::string>();
            draft.Events.push_back(*d.release());
          }
          ensureRenderer();
          renderer->LoadSubtitles(&draft);
          VideoFrame copy = *f;
          renderer->DrawSubtitles(copy, t / 1000.);
          shared = host.send(copy, meta);
          meta["visual"] = true;
        } else if (f && agentPreview) {
          VideoFrame copy = *f;
          agentPreview->DrawSubtitles(copy, t / 1000.);
          shared = host.send(copy, meta);
          meta["draft"] = true;
        } else if (f) {
          shared = host.send(*f, meta);
        }
      }
#endif
      Json items = Json::array({{{"type", "text"}, {"text", meta.dump()}}});
      if (!shared && a.value("image", false))
        appendImage(items, frame(n, false, true), 95);
      Json reply;
      reply["content"] = std::move(items);
      return reply;
    }
    auto at = [&](int ms) {
      int n = vc.FrameAtTime(ms);
      check(ms >= 0 && n >= 0 && n < provider->GetFrameCount(),
            "Time outside video");
      return n;
    };
    if (op == "video_seek") {
      vc.JumpToFrame(at(a.at("time_ms").get<int>()));
      return {{"time_ms", vc.TimeAtFrame(vc.GetFrameN())},
              {"frame", vc.GetFrameN()}};
    }
    if (op == "project_preview") {
      bool enabled = a.value("enabled", true);
      if (enabled) {
        load(q);
#ifdef _WIN32
        if (host.owner) {
          agentPreview = std::move(renderer);
          SetPropW(host.owner, L"Kadr.Draft", reinterpret_cast<HANDLE>(1));
          return {{ "enabled", true }};
        }
#endif
        last = -1;
        refresh();
      } else
        close();
      return {{"enabled", enabled}};
    }
    check(op == "video_frames", "Unknown operation");
    auto mode = a.value("mode", std::string("raw"));
    check(mode == "raw" || mode == "ass" || mode == "both", "Invalid mode");
    if (mode != "raw")
      load(q);
    std::vector<int> frames;
    if (a.contains("times_ms")) {
      check(a.at("times_ms").is_array() && a.at("times_ms").size() <= 6,
            "Invalid times");
      for (auto &t : a.at("times_ms"))
        frames.push_back(at(t.get<int>()));
    } else
      frames.push_back(vc.GetFrameN());
    check(!frames.empty(), "Empty times");
    auto items = Json::array();
    for (int n : frames) {
      const int ms = vc.TimeAtFrame(n);
      // A raw/draft pair must use the exact same decoded frame.
      auto raw = provider->GetFrame(n, ms, true);
      check(bool(raw), "Cannot decode frame");
      if (mode != "ass") {
        items.push_back(
            {{"type", "text"}, {"text", std::to_string(ms) + " ms raw"}});
        appendImage(items, GetImage(*raw));
      }
      if (mode != "raw") {
        items.push_back(
            {{"type", "text"}, {"text", std::to_string(ms) + " ms draft"}});
        appendImage(items, render(*raw, n));
      }
    }
    Json reply;
    reply["content"] = std::move(items);
    return reply;
  }
  void poll() {
#ifdef _WIN32
    if (!host.update(c))
      return;
#endif
    int interval =
        (c->videoController->IsPlaying() || steady_clock::now() < activeUntil)
            ? 12
            : 50;
    if (GetInterval() != interval)
      Start(interval);
    auto req = dir / "kadr.request";
    if (!fs::exists(req)) {
      if (window) {
        if (!c->project->VideoProvider() ||
            video != c->project->VideoName().string())
          close();
        else
          refresh();
      }
      return;
    }
    Json q;
    std::ifstream(req, std::ios::binary) >> q;
    auto id = q.at("id").get<std::string>();
    check(id.size() < 64 && id.find("kadr-") == 0 &&
              id.find_first_not_of("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQ"
                                   "RSTUVWXYZ0123456789_-") ==
                  std::string::npos,
          "Invalid id");
    fs::remove(req);
    if (duration_cast<milliseconds>(system_clock::now().time_since_epoch())
            .count() > q.at("deadline").get<int64_t>())
      return;
    Json result;
    try {
      result = run(q);
#ifdef _WIN32
      if (host.owner && q.value("studio", uint64_t(0)) !=
                            reinterpret_cast<uintptr_t>(host.owner)) {
        auto op = q.at("op").get<std::string>();
        if (op == "project_preview" || op == "video_seek" ||
            op == "video_player")
          SetPropW(host.owner, L"Kadr.Frame", reinterpret_cast<HANDLE>(1));
        if (op == "project_publish" || op == "project_open" ||
            op == "project_new" || op == "project_close" ||
            op == "project_select" || op == "editor_undo" ||
            op == "editor_redo" || op == "audio_open" || op == "video_open" ||
            op == "project_save" || op == "project_save_as")
          SetPropW(host.owner, L"Kadr.Update", reinterpret_cast<HANDLE>(1));
      }
#endif
    } catch (const agi::Exception &e) {
      result = {{"error", e.GetMessage()}};
    } catch (const std::exception &e) {
      result = {{"error", e.what()}};
    } catch (...) {
      result = {{"error", "Aegisub operation failed"}};
    }
    auto tmp = dir / (id + ".tmp");
    std::ofstream out(tmp, std::ios::binary);
    out << result.dump();
    out.close();
    if (out)
      fs::rename(tmp, dir / (id + ".reply"));
  }
  void Notify() override {
    if (busy || !c->parent->IsEnabled())
      return;
    for (auto *w : wxTopLevelWindows) {
      auto *dlg = dynamic_cast<wxDialog *>(w);
      if (dlg && dlg->IsModal())
        return;
    }
    busy = true;
    try {
      poll();
    } catch (...) {
      close();
    }
    busy = false;
  }
};
} // namespace
std::shared_ptr<void> StartKadr(agi::Context *c) {
  wxString dir;
  if (!wxGetEnv("KADR_BRIDGE", &dir) || dir.empty())
    return {};
  return std::make_shared<Bridge>(c, fs::u8path(dir.ToStdString(wxConvUTF8)));
}
