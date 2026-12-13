#pragma once
#ifdef _WIN32
#include "command/command.h"
#include <windows.h>
#include <wx/menu.h>

// Only the Studio process which created this editor can request commands.
// Standalone Aegisub and regular MCP clients do not use this transport.
static HWND studioOwner() {
  const char *value = std::getenv("KADR_STUDIO_HWND");
  if (!value)
    return nullptr;
  auto hwnd = reinterpret_cast<HWND>(std::strtoull(value, nullptr, 10));
  return IsWindow(hwnd) ? hwnd : nullptr;
}

struct StudioHost {
  HWND owner = studioOwner(), child = nullptr;
  DWORD ownerPid = 0;
  std::vector<std::string> actions;
  bool classic = false;
  HANDLE mapping = nullptr;
  unsigned char *buffer = nullptr;
  size_t capacity = 0;
  std::string name;
  void release() {
    if (buffer)
      UnmapViewOfFile(buffer);
    if (mapping)
      CloseHandle(mapping);
    buffer = nullptr;
    mapping = nullptr;
    capacity = 0;
  }
  ~StudioHost() { release(); }
  void init(wxWindow *frame) {
    if (!owner)
      return;
    GetWindowThreadProcessId(owner, &ownerPid);
    child = static_cast<HWND>(frame->GetHandle());
    SetPropW(owner, L"Kadr.Editor", child);
    frame->Bind(wxEVT_CLOSE_WINDOW, [this, frame](wxCloseEvent &evt) {
      if (owner && classic && evt.CanVeto() &&
          !GetPropW(owner, L"Kadr.Close")) {
        evt.Veto();
        finish(frame);
      } else
        evt.Skip();
    });
  }
  void finish(wxWindow *frame) {
    RemovePropW(owner, L"Kadr.Back");
    frame->Hide();
    classic = false;
    SetPropW(owner, L"Kadr.Update", reinterpret_cast<HANDLE>(1));
    RemovePropW(owner, L"Kadr.Action");
  }
  void describe(agi::Context *ctx, Json &meta, bool local) {
    if (!owner)
      return;
    meta["studio_hwnd"] = reinterpret_cast<uintptr_t>(owner);
    if (!local || classic)
      return;
    actions.clear();
    auto &list = meta["actions"] = Json::array();
    for (auto key : cmd::get_registered_commands()) {
      // Layout/focus operations target widgets in the optional full editor.
      if (key.find("recent/") == 0 || key.find("app/display") == 0 ||
          key.find("app/toggle") == 0 || key.find("video/tool/") == 0 ||
          key.find("video/zoom/") == 0 || key.find("grid/tag") == 0 ||
          key.find("audio/scroll") == 0 || key.find("audio/view") == 0 ||
          key.find("audio/go_to") == 0 ||
          key.find("tool/translation_assistant/") == 0 ||
          key.find("tool/styling_assistant/") == 0 || key == "video/detach" ||
          key == "video/focus_seek" || key == "video/copy_coordinates" ||
          key == "video/reset_pan" || key == "app/new_window" ||
          key == "app/exit" || key == "app/minimize" || key == "app/maximize" ||
          key == "app/language")
        continue;
      try {
        auto action = cmd::get(key);
        auto title = action->StrDisplay(ctx).ToStdString(wxConvUTF8);
        if (title.empty())
          title = std::string(key);
        actions.emplace_back(key);
        list.push_back({{"id", actions.size()},
                        {"key", actions.back()},
                        {"title", title},
                        {"help", action->StrHelp().ToStdString(wxConvUTF8)}});
      } catch (...) {
      }
    }
  }
  bool update(agi::Context *ctx) {
    if (!owner)
      return true;
    auto frame = ctx->parent;
    DWORD current = 0;
    GetWindowThreadProcessId(owner, &current);
    if (!current || current != ownerPid) {
      // A crashed shell must never strand a modified, invisible document.
      classic = false;
      owner = nullptr;
      if (ctx->subsController->IsModified()) {
        frame->Show();
        frame->Raise();
      } else
        frame->CallAfter([frame] { frame->Close(); });
      return false;
    }
    if (GetPropW(owner, L"Kadr.Close")) {
      classic = false;
      frame->CallAfter([studio = owner, frame] {
        if (!frame->Close())
          RemovePropW(studio, L"Kadr.Close");
      });
      return false;
    }
    auto id = reinterpret_cast<uintptr_t>(GetPropW(owner, L"Kadr.Action"));
    if (classic) {
      if (GetPropW(owner, L"Kadr.Back")) {
        RemovePropW(owner, L"Kadr.Back");
        finish(frame);
      }
      return true;
    }
    if (!id)
      return true;
    if (id == 65535) {
      classic = true;
      frame->Show();
      // STARTUPINFO can override the first ShowWindow with SW_HIDE.
      if (!IsWindowVisible(child))
        ShowWindow(child, SW_SHOWNORMAL);
      frame->Raise();
      return true;
    }
    try {
      auto action = cmd::get(actions.at(id - 1));
      if (!action->Validate(ctx))
        throw std::runtime_error("Unavailable");
      (*action)(ctx);
    } catch (...) {
      SetPropW(owner, L"Kadr.Failed", reinterpret_cast<HANDLE>(1));
      RemovePropW(owner, L"Kadr.Action");
      return false;
    }
    SetPropW(owner, L"Kadr.Update", reinterpret_cast<HANDLE>(1));
    RemovePropW(owner, L"Kadr.Action");
    return false;
  }
  bool send(const VideoFrame &frame, Json &meta) {
    if (!owner || frame.width <= 0 || frame.height <= 0 ||
        frame.pitch < 4LL * frame.width ||
        frame.data.size() < static_cast<uint64_t>(frame.pitch) * frame.height)
      return false;
    size_t stride = static_cast<size_t>(frame.width) * 4;
    size_t bytes = stride * frame.height;
    if (capacity != bytes) {
      release();
      name = "Local\\KadrPixels-" + std::to_string(GetCurrentProcessId()) +
             "-" + std::to_string(GetTickCount64());
      mapping = CreateFileMappingA(INVALID_HANDLE_VALUE, nullptr,
                                   PAGE_READWRITE, bytes >> 32,
                                   static_cast<DWORD>(bytes), name.c_str());
      if (!mapping || GetLastError() == ERROR_ALREADY_EXISTS) {
        release();
        return false;
      }
      buffer = static_cast<unsigned char *>(
          MapViewOfFile(mapping, FILE_MAP_WRITE, 0, 0, bytes));
      if (!buffer) {
        release();
        return false;
      }
      capacity = bytes;
    }
    for (int y = 0; y < frame.height; ++y) {
      auto offset =
          static_cast<size_t>(frame.flipped ? frame.height - 1 - y : y) *
          frame.pitch;
      std::memcpy(buffer + stride * y, frame.data.data() + offset, stride);
    }
    meta["mapping"] = name;
    meta["width"] = frame.width;
    meta["height"] = frame.height;
    return true;
  }
};
#endif
