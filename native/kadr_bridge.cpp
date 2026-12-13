#include "ass_attachment.h"
#include "subtitle_format.h"
#include <cstdio>
#include <ctime>
#include <libaegisub/audio/provider.h>
#include <libaegisub/exception.h>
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
#include "video_controller.h"
#include "video_frame.h"
#include <chrono>
#include <filesystem>
#include <fstream>
#include <nlohmann/json.hpp>
#include <sstream>
#include <wx/base64.h>
#include <wx/frame.h>
#include <wx/mstream.h>
#include <wx/statbmp.h>
#include <wx/timer.h>
#include <wx/utils.h>
#include <wx/weakref.h>

namespace {
using Json = nlohmann::json;
namespace fs = std::filesystem;
using namespace std::chrono;
void check(bool ok, const char *why) {
  if (!ok)
    throw std::runtime_error(why);
}

struct Bridge final : wxTimer {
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
    agi::fs::path filename(path.native());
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
  std::string source, revision, video;
  std::vector<int> ids;
  std::unique_ptr<DialogProgress> progress;
  std::unique_ptr<SubtitlesProvider> renderer;
  wxWeakRef<wxFrame> window;
  wxStaticBitmap *view = nullptr;
  int last = -1;
  bool busy = false;
  Bridge(agi::Context *c, fs::path dir) : c(c), dir(dir) {
    if (!wxImage::FindHandler(wxBITMAP_TYPE_JPEG))
      wxImage::AddHandler(new wxJPEGHandler);
    Start(50);
  }
  ~Bridge() {
    Stop();
    close();
  }
  void close() {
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
  Json pull(std::string id) {
    if (!revision.empty() && source == snapshot(*c->ass) && ids == keys() &&
        video == fs::path(c->project->VideoName().native()).u8string())
      id = revision;
    else
      close();
    revision = id;
    source = snapshot(*c->ass);
    ids = keys();
    video = fs::path(c->project->VideoName().native()).u8string();
    Json meta = {
        {"revision", id}, {"video", video}, {"selection", Json::array()}};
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
  void load(const Json &q) {
    if (!renderer) {
      progress = std::make_unique<DialogProgress>(c->parent);
      renderer = SubtitlesProviderFactory::GetProvider(progress.get());
      check(bool(renderer), "Missing subtitle renderer");
    }
    AssFile draft;
    parse(q, draft);
    renderer->LoadSubtitles(&draft);
  }
  wxImage frame(int n, bool draw) {
    auto f = c->videoController->GetFrame(n, true);
    check(bool(f), "Cannot decode frame");
    wxImage img;
    if (draw) {
      VideoFrame copy = *f;
      renderer->DrawSubtitles(copy, c->videoController->TimeAtFrame(n) / 1000.);
      img = GetImage(copy);
    } else
      img = GetImage(*f);
    double scale =
        std::min({1., 960. / img.GetWidth(), 540. / img.GetHeight()});
    if (scale < 1)
      img.Rescale(std::max(1, int(scale * img.GetWidth())),
                  std::max(1, int(scale * img.GetHeight())),
                  wxIMAGE_QUALITY_BILINEAR);
    return img;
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
    if (op == "project_pull")
      return pull(q.at("id"));
    check(!revision.empty() && q.at("revision") == revision &&
              video == fs::path(c->project->VideoName().native()).u8string() &&
              source == snapshot(*c->ass) && ids == keys(),
          "Project changed. Pull again.");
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
      int64_t rate = p->GetSampleRate(), start = a.value("start_ms", 0),
              end = a.value("end_ms", 0);
      int threshold = a.value("threshold", 250), minms = a.value("min_ms", 150);
      check(rate > 0 && start >= 0 && end > start && end - start <= 60000 &&
                threshold >= 0 && threshold <= 32767 && minms > 0,
            "Invalid audio range or threshold");
      check(end * rate / 1000 <= p->GetNumSamples(),
            "Audio range outside track");
      std::vector<int16_t> buf(rate / 50 + 2);
      Json spans = Json::array();
      int64_t first = -1;
      for (int64_t ms = start; ms < end; ms += 20) {
        auto to = std::min(ms + 20, end);
        auto count = to * rate / 1000 - ms * rate / 1000;
        p->GetInt16MonoAudio(buf.data(), ms * rate / 1000, count);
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
    for (int n : frames)
      for (bool draw : {false, true}) {
        if (mode != "both" && draw != (mode == "ass"))
          continue;
        wxMemoryOutputStream out;
        check(frame(n, draw).SaveFile(out, wxBITMAP_TYPE_JPEG),
              "JPEG encoding failed");
        std::vector<char> bytes(out.GetSize());
        out.CopyTo(bytes.data(), bytes.size());
        items.push_back({{"type", "text"},
                         {"text", std::to_string(vc.TimeAtFrame(n)) +
                                      (draw ? " ms draft" : " ms raw")}});
        items.push_back(
            {{"type", "image"},
             {"mimeType", "image/jpeg"},
             {"data",
              wxBase64Encode(bytes.data(), bytes.size()).ToStdString()}});
      }
    return {{"content", items}};
  }
  void poll() {
    auto req = dir / "kadr.request";
    if (!fs::exists(req)) {
      if (window) {
        if (!c->project->VideoProvider() ||
            video != fs::path(c->project->VideoName().native()).u8string())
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
