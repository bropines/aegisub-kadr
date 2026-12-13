// Windows diagnostic client. Never publishes or modifies subtitle data.
#define NOMINMAX
#define WIN32_LEAN_AND_MEAN
#define _WIN32_WINNT 0x0A00
#include <array>
#include <filesystem>
#include <windows.h>
#include <objidl.h>
#include <propidl.h>
#include <shellapi.h>
#include <gdiplus.h>
#include <memory>
#include <nlohmann/json.hpp>
#include <optional>
#include <shlobj.h>
#include <shlwapi.h>
#include <stdexcept>
#include <string>
#include <wincrypt.h>
#include <commdlg.h>
using namespace std;
namespace fs = std::filesystem;
using J = nlohmann::json;

wstring wide(const string &s) {
  if (s.empty())
    return {};
  int n = MultiByteToWideChar(CP_UTF8, 0, s.data(), int(s.size()), nullptr, 0);
  wstring w(n, L' ');
  MultiByteToWideChar(CP_UTF8, 0, s.data(), int(s.size()), w.data(), n);
  return w;
}
void require(bool ok, const char *detail) {
  if (!ok)
    throw runtime_error(detail);
}
void winCheck(bool ok, const string &what) {
  if (!ok)
    throw runtime_error(what + " (Win32 " + to_string(GetLastError()) + ")");
}
struct Handle {
  HANDLE value = nullptr;
  Handle() = default;
  Handle(const Handle &) = delete;
  ~Handle() { reset(); }
  void reset(HANDLE next = nullptr) {
    if (value)
      CloseHandle(value);
    value = next;
  }
  operator HANDLE() const { return value; }
};
// Some MinGW std::filesystem versions resolve UNC paths as drive-relative.
fs::path absolutePath(const fs::path &path) {
  wchar_t full[32768];
  DWORD n = GetFullPathNameW(path.c_str(), 32768, full, nullptr);
  winCheck(n > 0 && n < 32768, "GetFullPathName");
  return fs::path(full);
}
struct Paths {
  fs::path home, server, editor, bridge;
  bool live = true, check = false;
  void read() {
    wchar_t buf[32768];
    DWORD n = GetModuleFileNameW(nullptr, buf, 32768);
    winCheck(n > 0 && n < 32768, "GetModuleFileName");
    home = fs::path(buf).parent_path();
    server = home / L"aegisub-kadr.exe";
    for (auto f : {L"aegisub.exe", L"Aegisub\\aegisub.exe", L"aegisub64.exe",
                   L"Aegisub\\aegisub64.exe"}) {
      editor = home / f;
      if (fs::is_regular_file(editor))
        break;
    }
    if (!fs::is_regular_file(editor) && fs::is_regular_file(home / L"Automation\\kadr.lua")) live = false;
    bool explicitEditor = false;
    n = GetEnvironmentVariableW(L"KADR_BRIDGE", buf, 32768);
    if (n && n < 32768)
      bridge = buf;
    int argc = 0;
    LPWSTR *argv = CommandLineToArgvW(GetCommandLineW(), &argc);
    winCheck(argv, "CommandLineToArgvW");
    for (int i = 1; i < argc; ++i) {
      wstring opt = argv[i];
      if (opt == L"--bridge" && i + 1 < argc)
        bridge = absolutePath(argv[++i]);
      else if (opt == L"--editor" && i + 1 < argc) {
        explicitEditor = true;
        editor = absolutePath(argv[++i]);
      }
      else if (opt == L"--snapshot")
        live = false;
      else if (opt == L"--check")
        check = true;
      else
        throw runtime_error("Usage: aegisub-kadr-gui.exe [--bridge DIR] [--editor EXE] "
                            "[--snapshot] [--check]");
    }
    LocalFree(argv);
    if (!live && !explicitEditor) editor.clear();
    if (bridge.empty()) {
      require(SUCCEEDED(SHGetFolderPathW(
                  nullptr, live ? CSIDL_LOCAL_APPDATA : CSIDL_APPDATA, nullptr,
                  0, buf)),
              "AppData not found");
      bridge = fs::path(buf) / (live ? L"Kadr\\bridge" : L"Aegisub");
    }
    bridge = absolutePath(bridge);
    fs::create_directories(bridge);
    if (live)
      winCheck(SetEnvironmentVariableW(L"KADR_BRIDGE", bridge.c_str()),
               "KADR_BRIDGE");
  }
} paths;

// Path arguments cannot contain a quote. Escape trailing backslashes before the
// final quote.
wstring quoted(const fs::path &path) {
  wstring s = path.wstring();
  auto i = s.find_last_not_of(L'\\');
  return L"\"" + s + wstring(s.size() - 1 - i, L'\\') + L"\"";
}
bool launchEditor(HWND owner) {
  if (!fs::is_regular_file(paths.editor)) {
    wchar_t file[32768] = {};
    OPENFILENAMEW dialog{};
    dialog.lStructSize = sizeof(dialog);
    dialog.hwndOwner = owner;
    dialog.lpstrTitle = paths.live ? L"Укажите Aegisub с нативным мостом Kadr"
                                   : L"Укажите Aegisub";
    dialog.lpstrFilter = L"Aegisub (*.exe)\0*.exe\0";
    dialog.lpstrFile = file;
    dialog.nMaxFile = 32768;
    dialog.Flags = OFN_NOCHANGEDIR | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST;
    if (!GetOpenFileNameW(&dialog))
      return false;
    paths.editor = file;
  }
  STARTUPINFOW si{};
  si.cb = sizeof(si);
  PROCESS_INFORMATION pi{};
  auto cmd = quoted(paths.editor);
  winCheck(CreateProcessW(paths.editor.c_str(), cmd.data(), nullptr, nullptr,
                          FALSE, 0, nullptr, paths.editor.parent_path().c_str(),
                          &si, &pi),
           "CreateProcess Aegisub");
  CloseHandle(pi.hThread);
  CloseHandle(pi.hProcess);
  return true;
}

struct Rpc {
  Handle process, input, output;
  string buffer;
  int serial = 0;
  ULONGLONG deadline = 0;
  string waiting;
  ~Rpc() { stop(); }
  void stop() {
    input.reset();
    output.reset();
    if (process && WaitForSingleObject(process, 180) == WAIT_TIMEOUT)
      TerminateProcess(process, 1);
    process.reset();
    waiting.clear();
    buffer.clear();
  }
  void start() {
    stop();
    require(fs::is_regular_file(paths.server),
            "Place aegisub-kadr.exe next to aegisub-kadr-gui.exe.");
    SECURITY_ATTRIBUTES sa{sizeof(sa), nullptr, TRUE};
    Handle childIn, childOut, err;
    winCheck(CreatePipe(&childIn.value, &input.value, &sa, 16384),
             "CreatePipe stdin");
    winCheck(CreatePipe(&output.value, &childOut.value, &sa, 65536),
             "CreatePipe stdout");
    winCheck(SetHandleInformation(input, HANDLE_FLAG_INHERIT, 0) &&
                 SetHandleInformation(output, HANDLE_FLAG_INHERIT, 0),
             "SetHandleInformation");
    HANDLE sink =
        CreateFileW(L"NUL", GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE,
                    &sa, OPEN_EXISTING, 0, nullptr);
    winCheck(sink != INVALID_HANDLE_VALUE, "NUL");
    err.reset(sink);
    STARTUPINFOW si{};
    si.cb = sizeof(si);
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdInput = childIn;
    si.hStdOutput = childOut;
    si.hStdError = err;
    PROCESS_INFORMATION pi{};
    auto cmd = quoted(paths.server) + (paths.live ? L" --live" : L"") +
               L" --bridge " + quoted(paths.bridge);
    winCheck(CreateProcessW(paths.server.c_str(), cmd.data(), nullptr, nullptr,
                            TRUE, CREATE_NO_WINDOW, nullptr, paths.home.c_str(),
                            &si, &pi),
             "CreateProcess aegisub-kadr.exe");
    CloseHandle(pi.hThread);
    process.reset(pi.hProcess);
    request("initialize",
            {{"protocolVersion", "2025-11-25"},
             {"capabilities", J::object()},
             {"clientInfo", {{"name", "aegisub-kadr-gui"}, {"version", "1.0"}}}});
  }
  void send(J packet) {
    packet["jsonrpc"] = "2.0";
    auto line = packet.dump() + "\n";
    DWORD sent = 0;
    winCheck(
        WriteFile(input, line.data(), DWORD(line.size()), &sent, nullptr) &&
            sent == line.size(),
        "MCP write");
  }
  void request(const string &method, J params = J::object()) {
    require(waiting.empty(), "MCP busy");
    send({{"id", ++serial}, {"method", method}, {"params", params}});
    deadline = GetTickCount64() + 22000;
    waiting = method == "tools/call" ? params["name"].get<string>() : method;
  }
  void tool(const string &name, J args = J::object()) {
    request("tools/call", {{"name", name}, {"arguments", args}});
  }
  // Drain stdout without blocking the GUI thread while the editor is busy.
  optional<J> poll() {
    require(GetTickCount64() < deadline, "MCP timeout");
    for (int i = 0; i < 32; ++i) {
      DWORD avail = 0, got = 0;
      winCheck(PeekNamedPipe(output, nullptr, 0, nullptr, &avail, nullptr),
               "MCP disconnected");
      if (!avail)
        break;
      char chunk[16384];
      winCheck(ReadFile(output, chunk, min<DWORD>(sizeof(chunk), avail), &got,
                        nullptr),
               "MCP read");
      buffer.append(chunk, got);
      require(buffer.size() <= 32 * 1024 * 1024, "MCP response too large");
      if (!buffer.empty() && buffer.back() == '\n') {
        J reply = J::parse(buffer);
        buffer.clear();
        require(reply.at("id") == serial, "Unexpected MCP request ID");
        if (reply.contains("error"))
          throw runtime_error(reply["error"].dump());
        waiting.clear();
        return reply.at("result");
      }
    }
    return nullopt;
  }
  optional<J> handshake() {
    string method = waiting;
    auto reply = poll();
    if (!reply)
      return nullopt;
    if (method == "initialize") {
      send({{"method", "notifications/initialized"}});
      request("tools/list");
      return nullopt;
    }
    return reply;
  }
} rpc;

struct Photo {
  IStream *stream = nullptr;
  unique_ptr<Gdiplus::Image> image;
  ~Photo() { clear(); }
  void clear() {
    image.reset();
    if (stream)
      stream->Release();
    stream = nullptr;
  }
  void load(const string &b64) {
    DWORD n = 0;
    winCheck(CryptStringToBinaryA(b64.data(), DWORD(b64.size()),
                                  CRYPT_STRING_BASE64, nullptr, &n, nullptr,
                                  nullptr),
             "Invalid JPEG base64");
    vector<BYTE> bytes(n);
    winCheck(CryptStringToBinaryA(b64.data(), DWORD(b64.size()),
                                  CRYPT_STRING_BASE64, bytes.data(), &n,
                                  nullptr, nullptr),
             "JPEG decode");
    clear();
    stream = SHCreateMemStream(bytes.data(), n);
    require(stream, "Cannot open JPEG stream");
    image.reset(Gdiplus::Image::FromStream(stream));
    if (!image || image->GetLastStatus() != Gdiplus::Ok) {
      clear();
      throw runtime_error("Invalid JPEG image");
    }
  }
} photo;
constexpr COLORREF bg = RGB(238, 242, 246), navy = RGB(21, 35, 53),
                   ink = RGB(31, 46, 65), muted = RGB(85, 104, 121),
                   white = RGB(255, 255, 255), sea = RGB(0, 108, 100),
                   glow = RGB(120, 237, 201);
enum Id {
  StartEditor = 101,
  Connect,
  Pull,
  Status,
  Read,
  Raw,
  Subtitled,
  Seek,
  Millis,
  Report,
  Log,
  ClearLog
};
HWND mainWindow = nullptr;
HFONT body = nullptr, bold = nullptr, title = nullptr, mono = nullptr;
HBRUSH whiteBrush = nullptr;
int dpi = 96;
bool mcpReady = false, loaded = false, requestError = false;
int active = 1;
wstring clipName = L"Нет снимка проекта", caption, lastTime,
        service = L"Запуск MCP";
int px(int n) { return MulDiv(n, dpi, 96); }
int units(int n) { return MulDiv(n, 96, dpi); }
HWND ctl(int id) { return GetDlgItem(mainWindow, id); }
HFONT font(int size, int weight = FW_NORMAL,
           const wchar_t *name = L"Segoe UI") {
  return CreateFontW(-px(size), 0, 0, 0, weight, FALSE, FALSE, FALSE,
                     DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
                     CLEARTYPE_QUALITY, DEFAULT_PITCH, name);
}
void logMsg(const wstring &msg) {
  SYSTEMTIME now;
  GetLocalTime(&now);
  wchar_t timestamp[32];
  swprintf(timestamp, 32, L"%02d:%02d:%02d   ", now.wHour, now.wMinute,
           now.wSecond);
  wstring line = timestamp + msg + L"\r\n";
  HWND dst = ctl(Log);
  if (GetWindowTextLengthW(dst) > 56000)
    SetWindowTextW(dst, L"");
  SendMessageW(dst, EM_SETSEL, WPARAM(-1), LPARAM(-1));
  SendMessageW(dst, EM_REPLACESEL, FALSE, LPARAM(line.c_str()));
  SendMessageW(dst, EM_SCROLLCARET, 0, 0);
}
wstring timecode(int ms) {
  wchar_t buffer[48];
  swprintf(buffer, 48, L"%02d:%02d:%02d.%03d", ms / 3600000, ms / 60000 % 60,
           ms / 1000 % 60, ms % 1000);
  return buffer;
}
void drawText(HDC dc, const wstring &s, HFONT face, COLORREF color, RECT r,
              UINT align = DT_LEFT) {
  auto old = SelectObject(dc, face);
  SetBkMode(dc, TRANSPARENT);
  SetTextColor(dc, color);
  DrawTextW(dc, s.c_str(), -1, &r,
            align | DT_NOPREFIX | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
  SelectObject(dc, old);
}
void fill(HDC dc, RECT r, COLORREF color, int corner = 0) {
  auto brush = CreateSolidBrush(color);
  if (corner) {
    auto old = SelectObject(dc, brush);
    auto pen = SelectObject(dc, GetStockObject(NULL_PEN));
    RoundRect(dc, r.left, r.top, r.right, r.bottom, px(corner), px(corner));
    SelectObject(dc, pen);
    SelectObject(dc, old);
  } else
    FillRect(dc, &r, brush);
  DeleteObject(brush);
}
RECT box(int x, int y, int w, int h) {
  return {px(x), px(y), px(x + w), px(y + h)};
}
void button(DRAWITEMSTRUCT &item) {
  auto id = item.CtlID;
  bool disabled = item.itemState & ODS_DISABLED,
       pressed = item.itemState & ODS_SELECTED;
  bool dark = id == Pull || id == Seek;
  auto dc = item.hDC;
  auto r = item.rcItem;
  fill(dc, r, (id == ClearLog || id == Read || id == Status) ? white : bg);
  fill(dc, r,
       disabled  ? RGB(225, 231, 236)
       : pressed ? RGB(42, 71, 91)
       : dark    ? sea
                 : RGB(213, 226, 235),
       9);
  wchar_t label[96];
  GetWindowTextW(item.hwndItem, label, 96);
  drawText(dc, label, bold,
           disabled          ? RGB(121, 135, 150)
           : dark || pressed ? white
                             : ink,
           r, DT_CENTER);
  if (item.itemState & ODS_FOCUS) {
    InflateRect(&r, -px(4), -px(4));
    DrawFocusRect(dc, &r);
  }
}
void place(int id, int x, int y, int w, int h) {
  RECT r = box(x, y, w, h);
  MoveWindow(ctl(id), r.left, r.top, r.right - r.left, r.bottom - r.top, TRUE);
}
struct Layout {
  int w, h, split, stage;
  Layout() {
    RECT rc;
    GetClientRect(mainWindow, &rc);
    w = units(rc.right);
    h = units(rc.bottom);
    split = w - clamp(w * 34 / 100, 300, 480) - 20;
    stage = h - 212;
  }
};
void arrange() {
  Layout l;
  int x = l.split, w = l.w - x - 20;
  place(StartEditor, 20, 78, 185, 36);
  place(Connect, 215, 78, 148, 36);
  place(Pull, 373, 78, 162, 36);
  place(Raw, 20, l.stage + 10, 107, 36);
  place(Subtitled, 135, l.stage + 10, 125, 36);
  place(Millis, x - 230, l.stage + 12, 100, 32);
  place(Seek, x - 123, l.stage + 10, 109, 36);
  place(Report, x + 15, 210, w - 30, l.stage - 210);
  place(Status, x + 15, l.stage + 10, (w - 38) / 2, 32);
  place(Read, x + 23 + (w - 38) / 2, l.stage + 10, (w - 38) / 2, 32);
  place(ClearLog, l.w - 125, l.stage + 74, 88, 26);
  place(Log, 36, l.stage + 106, l.w - 72, 88);
  InvalidateRect(mainWindow, nullptr, FALSE);
}
void paint(HDC target) {
  Layout l;
  RECT rc;
  GetClientRect(mainWindow, &rc);
  auto dc = CreateCompatibleDC(target);
  auto bm = CreateCompatibleBitmap(target, rc.right, rc.bottom);
  auto original = SelectObject(dc, bm);
  int w = l.w, x = l.split, n = l.stage;
  fill(dc, rc, bg);
  fill(dc, box(0, 0, w + 1, 60), navy);
  fill(dc, box(21, 16, 28, 28), glow, 8);
  drawText(dc, L"K", title, navy, box(21, 15, 28, 29), DT_CENTER);
  drawText(dc, L"KADR", title, white, box(60, 0, 86, 60));
  drawText(dc,
           paths.live ? L"Live   /   Диагностика" : L"Lua   /   Диагностика",
           body, RGB(195, 211, 228), box(148, 0, 260, 60));
  auto led = requestError           ? RGB(255, 154, 131)
             : !rpc.waiting.empty() ? RGB(255, 201, 101)
                                    : glow;
  drawText(dc, service, bold, led, box(415, 0, w - 461, 60), DT_RIGHT);
  fill(dc, box(w - 35, 25, 11, 11), led, 11);
  drawText(dc, L"Папка обмена", bold, muted, box(552, 74, 155, 22));
  drawText(dc, paths.bridge.wstring(), body, ink, box(552, 96, w - 572, 22));
  RECT stage = box(20, 132, x - 54, n - 132);
  fill(dc, stage, RGB(14, 24, 36), 12);
  if (photo.image) {
    Gdiplus::Graphics g(dc);
    auto iw = photo.image->GetWidth(), ih = photo.image->GetHeight();
    double ratio = min((stage.right - stage.left) / double(iw),
                       (stage.bottom - stage.top) / double(ih));
    int dw = max(1, int(iw * ratio)), dh = max(1, int(ih * ratio));
    g.SetInterpolationMode(Gdiplus::InterpolationModeHighQualityBicubic);
    g.DrawImage(photo.image.get(), (stage.left + stage.right - dw) / 2,
                (stage.top + stage.bottom - dh) / 2, dw, dh);
  } else {
    int center = (132 + n) / 2;
    drawText(dc, L"Кадр из Aegisub", title, white,
             box(30, center - 30, x - 74, 36), DT_CENTER);
    drawText(dc,
             loaded ? L"Нажмите «Кадр» для просмотра"
                    : L"Откройте видео и получите проект",
             body, RGB(178, 200, 222), box(30, center + 8, x - 74, 28),
             DT_CENTER);
  }
  drawText(dc, L"мс", body, muted, box(x - 260, n + 10, 26, 36), DT_CENTER);
  fill(dc, box(x, 132, w - x - 20, n + 55 - 132), white, 12);
  drawText(dc, clipName, bold, ink, box(x + 15, 142, w - x - 50, 25));
  drawText(dc, caption.empty() ? L"Субтитры и позиция плеера" : caption, body,
           muted, box(x + 15, 168, w - x - 50, 27));
  fill(dc, box(x + 15, 201, w - x - 50, 1), bg);
  fill(dc, box(20, n + 67, w - 40, 136), white, 12);
  drawText(dc, L"Журнал", bold, ink, box(36, n + 71, 92, 32));
  drawText(dc, lastTime, body, sea, box(128, n + 71, w - 270, 32), DT_RIGHT);
  BitBlt(target, 0, 0, rc.right, rc.bottom, dc, 0, 0, SRCCOPY);
  SelectObject(dc, original);
  DeleteObject(bm);
  DeleteDC(dc);
}
void sync() {
  bool idle = rpc.waiting.empty();
  EnableWindow(ctl(StartEditor), idle);
  EnableWindow(ctl(Connect), idle);
  EnableWindow(ctl(Pull), idle && mcpReady);
  EnableWindow(ctl(Status), idle && mcpReady);
  for (int id : {Read, Raw, Subtitled, Millis, Seek})
    EnableWindow(ctl(id),
                 idle && loaded && (paths.live || id == Read || id == Raw));
  if (!idle)
    service = L"Ожидание  /  " + wide(rpc.waiting);
  InvalidateRect(mainWindow, nullptr, FALSE);
}
void setup() {
  body = font(15);
  bold = font(15, FW_SEMIBOLD);
  title = font(21, FW_BOLD);
  mono = font(14, FW_NORMAL, L"Consolas");
  whiteBrush = CreateSolidBrush(white);
  auto create = [](int id, const wchar_t *cls, const wchar_t *label,
                   DWORD style, HFONT face) {
    HWND h = CreateWindowExW(
        0, cls, label, WS_CHILD | WS_VISIBLE | WS_TABSTOP | style, 0, 0, 1, 1,
        mainWindow, HMENU(INT_PTR(id)), GetModuleHandleW(nullptr), nullptr);
    winCheck(h, "Create control");
    SendMessageW(h, WM_SETFONT, WPARAM(face), FALSE);
  };
  auto add = [&](int id, const wchar_t *label) {
    create(id, L"BUTTON", label, BS_OWNERDRAW, bold);
  };
  add(StartEditor, L"Открыть Aegisub");
  add(Connect, L"Проверить");
  add(Pull, L"Получить проект");
  add(Raw, L"Кадр");
  add(Subtitled, L"С титрами");
  create(Millis, L"EDIT", L"0", ES_CENTER | ES_NUMBER | WS_BORDER, mono);
  SendMessageW(ctl(Millis), EM_SETLIMITTEXT, 10, 0);
  add(Seek, L"Перейти");
  add(Status, L"Состояние");
  add(Read, L"Реплики");
  auto flags = ES_MULTILINE | ES_AUTOVSCROLL | WS_VSCROLL | ES_READONLY;
  create(Report, L"EDIT",
         L"1. Запустите Aegisub.\r\n\r\n2. Откройте субтитры и "
         L"видео.\r\n\r\n3. Нажмите «Получить проект».",
         flags, body);
  add(ClearLog, L"Очистить");
  create(Log, L"EDIT", L"", flags, mono);
  SendMessageW(ctl(Log), EM_SETLIMITTEXT, 65535, 0);
  arrange();
  SetTimer(mainWindow, 1, 35, nullptr);
}
wstring reportString(const J &value) {
  wstring text;
  auto s = wide(value.dump(2));
  for (auto c : s) {
    if (c == L'\n')
      text += L'\r';
    text += c;
  }
  return text;
}
void showSnapshot(const J &v) {
  const auto &s = v.at("snapshot");
  if (!s.is_object())
    return;
  if (s.contains("active") && s["active"].is_number_integer())
    active = max(1, s["active"].get<int>());
  else
    active = 1;
  auto count = s.contains("selection") ? s["selection"].size() : 0;
  clipName = L"Проект без видео";
  if (s.contains("video") && s["video"].is_string() &&
      !s["video"].get<string>().empty())
    clipName = fs::path(wide(s["video"].get<string>())).filename().wstring();
  caption = L"Реплика " + to_wstring(active) + L"   /   Выделено " +
            to_wstring(count);
  if (s.contains("time_ms") && s["time_ms"].is_number_integer()) {
    auto ms = s["time_ms"].get<int>();
    SetWindowTextW(ctl(Millis), to_wstring(ms).c_str());
    lastTime = L"Снимок    " + timecode(ms);
  }
  loaded = true;
}
void lines() {
  rpc.tool("ass_read", {{"offset", max(0, active - 3)}, {"limit", 15}});
}
void finish(const string &method, const J &reply) {
  requestError = false;
  if (method == "tools/list") {
    const auto &tools = reply.at("tools");
    wstring names = L"Инструменты MCP\r\n";
    for (auto &t : tools)
      names += L"\r\n" + wide(t.at("name").get<string>());
    SetWindowTextW(ctl(Report), names.c_str());
    mcpReady = true;
    service = L"MCP готов   /   " + to_wstring(tools.size()) + L" инструментов";
    logMsg(service);
    return;
  }
  const auto &items = reply.at("content");
  auto text = items.at(0).at("text").get<string>();
  if (reply.value("isError", false)) {
    requestError = true;
    service = L"Ошибка  /  " + wide(method);
    auto detail = wide(text);
    if (text.find("timeout") != string::npos)
      detail +=
          L"\r\nПроверьте сборку Aegisub, путь к мосту и открытые диалоги.";
    if (text.find("Pull again") != string::npos ||
        text.find("pull again") != string::npos) {
      loaded = false;
      detail += L"\r\nПолучите проект заново.";
    }
    logMsg(wide(method) + L"   " + detail);
    SetWindowTextW(ctl(Report), detail.c_str());
    return;
  }
  logMsg(wide(method) + L"   OK");
  service = L"MCP готов";
  if (method == "video_frames") {
    for (auto &item : items)
      if (item.at("type") == "image") {
        photo.load(item.at("data").get_ref<const string &>());
        lastTime = wide(text) + L"    /    " +
                   to_wstring(photo.image->GetWidth()) + L" × " +
                   to_wstring(photo.image->GetHeight());
        return;
      }
    throw runtime_error("No JPEG returned");
  }
  J value = J::parse(text);
  if (method == "project_pull") {
    photo.clear();
    lastTime.clear();
    showSnapshot(value);
    logMsg(clipName + L"   " + caption);
    if (value["snapshot"].contains("frame_error"))
      logMsg(wide(value["snapshot"]["frame_error"].dump()));
    lines();
  } else if (method == "ass_read") {
    wstring bodyText =
        L"Всего строк   " + to_wstring(value.at("total").get<int>()) +
        L"   /   Стилей   " + to_wstring(value.at("styles").size()) + L"\r\n";
    for (auto &row : value.at("lines")) {
      int id = row.at("id");
      bodyText += id == active ? L"\r\n▶ " : L"\r\n   ";
      bodyText += to_wstring(id) + L"   " +
                  timecode(row.at("start_ms").get<int>()) + L"   " +
                  wide(row.at("style")) + L"\r\n";
      bodyText += wide(row.at("text")) + L"\r\n";
    }
    SetWindowTextW(ctl(Report), bodyText.c_str());
  } else if (method == "video_seek") {
    int ms = value.at("time_ms");
    SetWindowTextW(ctl(Millis), to_wstring(ms).c_str());
    logMsg(L"Позиция   " + timecode(ms));
    rpc.tool("video_frames");
  } else if (method == "subtitle_formats") {
    service = L"Aegisub на связи";
    logMsg(service);
    SetWindowTextW(ctl(Report),
                   (L"Чтение\r\n" + wide(value.at("read")) +
                    L"\r\n\r\nЗапись\r\n" + wide(value.at("write")))
                       .c_str());
  } else {
    SetWindowTextW(ctl(Report), reportString(value).c_str());
  }
}
void startMcp() {
  loaded = false;
  mcpReady = false;
  requestError = false;
  rpc.start();
  logMsg(paths.live ? L"Запуск aegisub-kadr.exe   /   Live"
                    : L"Запуск aegisub-kadr.exe   /   Lua");
}
void action(int id) {
  if (id == ClearLog) {
    SetWindowTextW(ctl(Log), L"");
    return;
  }
  if (!rpc.waiting.empty())
    return;
  switch (id) {
  case StartEditor:
    if (!launchEditor(mainWindow))
      break;
    logMsg(L"Запуск   " + paths.editor.wstring());
    break;
  case Connect:
    if (!mcpReady)
      startMcp();
    else if (paths.live)
      rpc.tool("subtitle_formats");
    else
      rpc.tool("project_status");
    break;
  case Pull:
    rpc.tool("project_pull");
    break;
  case Status:
    rpc.tool("project_status");
    break;
  case Read:
    lines();
    break;
  case Raw:
    rpc.tool("video_frames");
    break;
  case Subtitled:
    rpc.tool("video_frames", {{"mode", "ass"}});
    break;
  case Seek: {
    BOOL valid = FALSE;
    auto ms = GetDlgItemInt(mainWindow, Millis, &valid, FALSE);
    if (!valid || ms > INT_MAX) {
      logMsg(L"Введите позицию от 0 до 2147483647 мс.");
      return;
    }
    rpc.tool("video_seek", {{"time_ms", ms}});
    break;
  }
  }
  sync();
}
LRESULT CALLBACK procedure(HWND wnd, UINT msg, WPARAM wp, LPARAM lp) {
  try {
    switch (msg) {
    case WM_CREATE:
      mainWindow = wnd;
      setup();
      startMcp();
      sync();
      return 0;
    case WM_GETMINMAXINFO: {
      auto *limits = reinterpret_cast<MINMAXINFO *>(lp);
      limits->ptMinTrackSize = {px(890), px(635)};
      return 0;
    }
    case WM_SIZE:
      if (ctl(Log) && wp != SIZE_MINIMIZED)
        arrange();
      return 0;
    case WM_ERASEBKGND:
      return 1;
    case WM_PAINT: {
      PAINTSTRUCT ps;
      auto dc = BeginPaint(wnd, &ps);
      paint(dc);
      EndPaint(wnd, &ps);
      return 0;
    }
    case WM_DRAWITEM:
      button(*reinterpret_cast<DRAWITEMSTRUCT *>(lp));
      return TRUE;
    case WM_CTLCOLORSTATIC:
    case WM_CTLCOLOREDIT: {
      auto dc = HDC(wp);
      SetBkColor(dc, white);
      SetTextColor(dc, ink);
      return LRESULT(whiteBrush);
    }
    case WM_COMMAND:
      if (HIWORD(wp) == BN_CLICKED) {
        if (LOWORD(wp) == IDOK && GetFocus() == ctl(Millis))
          action(Seek);
        else
          action(LOWORD(wp));
      }
      return 0;
    case WM_TIMER:
      if (!rpc.waiting.empty()) {
        string method = rpc.waiting;
        auto result = rpc.handshake();
        if (result) {
          finish(method, *result);
          sync();
        }
      } else if (mcpReady &&
                 WaitForSingleObject(rpc.process, 0) == WAIT_OBJECT_0) {
        throw runtime_error("MCP exited. Retry connection.");
      }
      return 0;
    case WM_DESTROY:
      KillTimer(wnd, 1);
      rpc.stop();
      photo.clear();
      for (auto f : {body, bold, title, mono})
        DeleteObject(f);
      DeleteObject(whiteBrush);
      PostQuitMessage(0);
      return 0;
    }
  } catch (const exception &e) {
    if (!ctl(Log)) {
      MessageBoxW(wnd, wide(e.what()).c_str(), L"Kadr", MB_ICONERROR);
      return -1;
    }
    if (msg != WM_COMMAND || !rpc.waiting.empty()) {
      rpc.stop();
      loaded = false;
      mcpReady = false;
    }
    requestError = true;
    service = L"Ошибка   /   см. журнал";
    logMsg(wide(e.what()));
    sync();
    return 0;
  }
  return DefWindowProcW(wnd, msg, wp, lp);
}

int WINAPI wWinMain(HINSTANCE module, HINSTANCE, LPWSTR, int show) {
  try {
    paths.read();
    if (paths.check) {
      rpc.start();
      for (;;) {
        auto result = rpc.handshake();
        if (result) {
          for (auto &tool : result->at("tools"))
            if (tool.at("name") == (paths.live ? "video_seek" : "project_pull"))
              return 0;
          return 2;
        }
        Sleep(10);
      }
    }
    SetProcessDPIAware();
    HDC screen = GetDC(nullptr);
    dpi = GetDeviceCaps(screen, LOGPIXELSX);
    ReleaseDC(nullptr, screen);
    Gdiplus::GdiplusStartupInput input;
    ULONG_PTR gdip = 0;
    require(Gdiplus::GdiplusStartup(&gdip, &input, nullptr) == Gdiplus::Ok,
            "GDI+");
    WNDCLASSW cls{};
    cls.lpfnWndProc = procedure;
    cls.hInstance = module;
    cls.lpszClassName = L"KadrDiagnostic";
    cls.hCursor = LoadCursorW(nullptr, IDC_ARROW);
    cls.hIcon = LoadIconW(nullptr, IDI_APPLICATION);
    winCheck(RegisterClassW(&cls), "RegisterClass");
    RECT area{};
    SystemParametersInfoW(SPI_GETWORKAREA, 0, &area, 0);
    int width = min<int>(area.right - area.left, px(1120)),
        height = min<int>(area.bottom - area.top, px(788));
    auto wnd =
        CreateWindowExW(0, cls.lpszClassName, L"aegisub-kadr   /   Диагностика",
                        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                        (area.left + area.right - width) / 2,
                        (area.top + area.bottom - height) / 2, width, height,
                        nullptr, nullptr, module, nullptr);
    winCheck(wnd, "CreateWindow");
    ShowWindow(wnd, show);
    MSG msg;
    while (GetMessageW(&msg, nullptr, 0, 0) > 0) {
      if (!IsDialogMessageW(wnd, &msg)) {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
      }
    }
    Gdiplus::GdiplusShutdown(gdip);
    return 0;
  } catch (const exception &e) {
    if (!paths.check)
      MessageBoxW(nullptr, wide(e.what()).c_str(), L"Kadr", MB_ICONERROR);
    return 1;
  }
}
