#pragma once
#ifdef _WIN32
#include <windows.h>
#include <wx/menu.h>

// Only the Studio process which created this editor controls the embedded view.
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
  LONG_PTR style = 0, extended = 0;
  HMENU menu = nullptr;
  bool embedded = false;
  RECT last{};
  int lastTop = 0;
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
    style = GetWindowLongPtrW(child, GWL_STYLE);
    extended = GetWindowLongPtrW(child, GWL_EXSTYLE);
    menu = GetMenu(child);
    SetPropW(owner, L"Kadr.Editor", child);
  }
  void describe(wxWindow *frame, Json &meta) {
    if (!owner)
      return;
    meta["studio_hwnd"] = reinterpret_cast<uintptr_t>(owner);
    auto bar = static_cast<wxFrame *>(frame)->GetMenuBar();
    meta["menus"] = Json::array();
    for (size_t i = 0; bar && i < bar->GetMenuCount(); i++)
      meta["menus"].push_back(bar->GetMenuLabelText(i).ToStdString(wxConvUTF8));
  }
  void detach(wxWindow *frame) {
    if (!embedded)
      return;
    frame->Hide();
    SetParent(child, nullptr);
    SetWindowLongPtrW(child, GWL_STYLE, style & ~WS_VISIBLE);
    SetWindowLongPtrW(child, GWL_EXSTYLE, extended);
    SetMenu(child, menu);
    SetWindowPos(child, nullptr, 0, 0, 0, 0,
                 SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED |
                     SWP_NOACTIVATE);
    embedded = false;
  }
  bool update(agi::Context *ctx) {
    if (!owner)
      return true;
    auto frame = ctx->parent;
    DWORD current = 0;
    GetWindowThreadProcessId(owner, &current);
    if (!current || current != ownerPid) {
      // A crashed shell must never strand a modified, invisible document.
      detach(frame);
      owner = nullptr;
      if (ctx->subsController->IsModified()) {
        frame->Show();
        frame->Raise();
      } else
        frame->CallAfter([frame] { frame->Close(); });
      return false;
    }
    if (GetPropW(owner, L"Kadr.Close")) {
      detach(frame);
      frame->CallAfter([studio = owner, frame] {
        if (!frame->Close())
          RemovePropW(studio, L"Kadr.Close");
      });
      return false;
    }
    int top = static_cast<int>(
        reinterpret_cast<uintptr_t>(GetPropW(owner, L"Kadr.View")));
    if (!top) {
      detach(frame);
      return true;
    }
    RECT bounds{};
    GetClientRect(owner, &bounds);
    if (bounds.bottom <= top || IsIconic(owner))
      return true;
    if (!embedded) {
      SetMenu(child, nullptr);
      SetWindowLongPtrW(
          child, GWL_STYLE,
          (style & ~(WS_POPUP | WS_CAPTION | WS_THICKFRAME | WS_SYSMENU |
                     WS_MINIMIZEBOX | WS_MAXIMIZEBOX)) |
              WS_CHILD | WS_CLIPSIBLINGS);
      SetWindowLongPtrW(child, GWL_EXSTYLE,
                        extended & ~(WS_EX_APPWINDOW | WS_EX_WINDOWEDGE));
      SetParent(child, owner);
      embedded = true;
      if (GetParent(child) != owner) {
        detach(frame);
        RemovePropW(owner, L"Kadr.View");
        SetPropW(owner, L"Kadr.Failed", reinterpret_cast<HANDLE>(1));
        return true;
      }
      lastTop = -1;
    }
    if (top != lastTop || !EqualRect(&last, &bounds)) {
      SetWindowPos(child, HWND_TOP, 0, top, bounds.right, bounds.bottom - top,
                   SWP_FRAMECHANGED | SWP_NOACTIVATE);
      if (!frame->IsShown())
        frame->Show();
      last = bounds;
      lastTop = top;
    }
    auto item = reinterpret_cast<uintptr_t>(RemovePropW(owner, L"Kadr.Menu"));
    if (item && menu &&
        item <= static_cast<uintptr_t>(GetMenuItemCount(menu))) {
      POINT pt{static_cast<LONG>(
                   reinterpret_cast<uintptr_t>(GetPropW(owner, L"Kadr.MenuX"))),
               top};
      ClientToScreen(owner, &pt);
      auto popup = GetSubMenu(menu, static_cast<int>(item) - 1);
      if (popup)
        TrackPopupMenu(popup, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RIGHTBUTTON,
                       pt.x, pt.y, 0, child, nullptr);
      return false;
    }
    return true;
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
