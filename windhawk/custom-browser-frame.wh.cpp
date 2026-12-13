// ==WindhawkMod==
// @id              custom-browser-frame
// @name            Custom Browser window frame
// @description     Paints the custom-browser title bar and border with the colours from its theme, and can turn on the Windows 11 backdrop
// @version         1.0.0
// @author          custom-browser
// @include         custom-browser.exe
// @compilerOptions -ldwmapi -lgdi32
// ==/WindhawkMod==

// ==WindhawkModReadme==
/*
# Custom Browser window frame

Makes the window frame of custom-browser follow its theme. The browser draws all of its
own buttons and tabs, so a Windhawk mod can only change the frame around them: the title
bar, the border, the rounded corners and the backdrop. Windows 11 is needed for most of it.

Every second the mod reads the browser's `theme/tokens.json`, so changing a colour in the
browser's Theme editor changes the frame too.

Set **Theme file** to the full path of your `theme/tokens.json`.
*/
// ==/WindhawkModReadme==

// ==WindhawkModSettings==
/*
- tokensPath: C:\Users\you\OneDrive\Desktop\custom-browser\theme\tokens.json
  $name: Theme file
  $description: Full path of the browser's theme/tokens.json
- captionColor: tab_strip_background
  $name: Title bar colour
  $description: Name of a colour in the theme file (for example tab_strip_background or accent). Empty keeps the Windows colour.
- borderColor: accent
  $name: Border colour
  $description: Name of a colour in the theme file. Empty keeps the Windows colour.
- roundCorners: true
  $name: Rounded corners
- backdrop: none
  $name: Window backdrop
  $options:
  - none: Off
  - mica: Mica
  - acrylic: Acrylic
  - tabbed: Mica Alt
*/
// ==/WindhawkModSettings==

#include <windows.h>
#include <dwmapi.h>

#include <atomic>
#include <string>

#ifndef DWMWA_USE_IMMERSIVE_DARK_MODE
#define DWMWA_USE_IMMERSIVE_DARK_MODE 20
#endif
#ifndef DWMWA_WINDOW_CORNER_PREFERENCE
#define DWMWA_WINDOW_CORNER_PREFERENCE 33
#define DWMWA_BORDER_COLOR 34
#define DWMWA_CAPTION_COLOR 35
#define DWMWA_TEXT_COLOR 36
#define DWMWA_SYSTEMBACKDROP_TYPE 38
#endif

struct Settings {
    std::wstring tokensPath;
    std::string captionColor;
    std::string borderColor;
    bool roundCorners;
    int backdrop;  // DWM_SYSTEMBACKDROP_TYPE: 1 none, 2 mica, 3 acrylic, 4 tabbed
};

static Settings g_settings;
static CRITICAL_SECTION g_lock;
static std::atomic<bool> g_stop{false};
static std::atomic<bool> g_dirty{true};
static HANDLE g_thread;

static void LoadSettings() {
    PCWSTR path = Wh_GetStringSetting(L"tokensPath");
    PCWSTR caption = Wh_GetStringSetting(L"captionColor");
    PCWSTR border = Wh_GetStringSetting(L"borderColor");
    PCWSTR backdrop = Wh_GetStringSetting(L"backdrop");
    auto narrow = [](PCWSTR s) {
        std::string out;
        for (; *s; ++s) out += *s < 128 ? static_cast<char>(*s) : '?';
        return out;
    };
    EnterCriticalSection(&g_lock);
    g_settings.tokensPath = path;
    g_settings.captionColor = narrow(caption);
    g_settings.borderColor = narrow(border);
    g_settings.roundCorners = Wh_GetIntSetting(L"roundCorners") != 0;
    std::wstring b = backdrop;
    g_settings.backdrop = b == L"mica" ? 2 : b == L"acrylic" ? 3 : b == L"tabbed" ? 4 : 1;
    LeaveCriticalSection(&g_lock);
    Wh_FreeStringSetting(path);
    Wh_FreeStringSetting(caption);
    Wh_FreeStringSetting(border);
    Wh_FreeStringSetting(backdrop);
}

static std::string ReadFile(const std::wstring& path) {
    HANDLE f = CreateFileW(path.c_str(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                           OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (f == INVALID_HANDLE_VALUE) return {};
    std::string text;
    char buf[4096];
    DWORD got;
    while (text.size() < (1 << 20) && ReadFile(f, buf, sizeof buf, &got, nullptr) && got) {
        text.append(buf, got);
    }
    CloseHandle(f);
    return text;
}

// Finds `"name": "#rrggbb"` (the tokens file keeps each colour name once) and returns the
// colour as a COLORREF. The alpha part of #rrggbbaa is ignored.
static bool FindColor(const std::string& json, const std::string& name, COLORREF* out) {
    if (name.empty()) return false;
    std::string key = "\"" + name + "\"";
    size_t at = json.find(key);
    if (at == std::string::npos) return false;
    size_t hash = json.find('#', at + key.size());
    size_t colon = json.find(':', at + key.size());
    if (hash == std::string::npos || colon == std::string::npos || hash > colon + 4) return false;
    if (hash + 7 > json.size()) return false;
    unsigned v = 0;
    for (size_t i = 1; i <= 6; ++i) {
        char c = json[hash + i];
        int d = c >= '0' && c <= '9' ? c - '0' : c >= 'a' && c <= 'f' ? c - 'a' + 10
              : c >= 'A' && c <= 'F' ? c - 'A' + 10 : -1;
        if (d < 0) return false;
        v = v * 16 + d;
    }
    *out = RGB((v >> 16) & 255, (v >> 8) & 255, v & 255);
    return true;
}

static bool IsDark(COLORREF c) {
    return (GetRValue(c) * 299 + GetGValue(c) * 587 + GetBValue(c) * 114) / 1000 < 128;
}

static BOOL CALLBACK ApplyToWindow(HWND hwnd, LPARAM lparam) {
    DWORD pid = 0;
    GetWindowThreadProcessId(hwnd, &pid);
    if (pid != GetCurrentProcessId() || GetWindow(hwnd, GW_OWNER) || !IsWindowVisible(hwnd)) {
        return TRUE;
    }
    const Settings& s = g_settings;
    const std::string& json = *reinterpret_cast<const std::string*>(lparam);
    COLORREF caption, border;
    if (FindColor(json, s.captionColor, &caption)) {
        DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &caption, sizeof caption);
        BOOL dark = IsDark(caption);
        DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark, sizeof dark);
        COLORREF text = dark ? RGB(244, 244, 245) : RGB(30, 30, 32);
        DwmSetWindowAttribute(hwnd, DWMWA_TEXT_COLOR, &text, sizeof text);
    }
    if (FindColor(json, s.borderColor, &border)) {
        DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border, sizeof border);
    }
    int corners = s.roundCorners ? 2 : 1;  // round / do not round
    DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corners, sizeof corners);
    int backdrop = s.backdrop;
    DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop, sizeof backdrop);
    return TRUE;
}

static DWORD WINAPI Worker(LPVOID) {
    FILETIME last{};
    HWND lastTop = nullptr;
    while (!g_stop) {
        EnterCriticalSection(&g_lock);
        std::wstring path = g_settings.tokensPath;
        LeaveCriticalSection(&g_lock);
        WIN32_FILE_ATTRIBUTE_DATA info{};
        bool have = GetFileAttributesExW(path.c_str(), GetFileExInfoStandard, &info);
        HWND top = GetTopWindow(nullptr);
        bool changed = g_dirty.exchange(false) || top != lastTop ||
                       (have && CompareFileTime(&info.ftLastWriteTime, &last) != 0);
        if (changed) {
            std::string json = have ? ReadFile(path) : std::string();
            last = info.ftLastWriteTime;
            lastTop = top;
            EnterCriticalSection(&g_lock);
            EnumWindows(ApplyToWindow, reinterpret_cast<LPARAM>(&json));
            LeaveCriticalSection(&g_lock);
        }
        Sleep(1000);
    }
    return 0;
}

BOOL Wh_ModInit() {
    InitializeCriticalSection(&g_lock);
    LoadSettings();
    g_thread = CreateThread(nullptr, 0, Worker, nullptr, 0, nullptr);
    return TRUE;
}

void Wh_ModSettingsChanged() {
    LoadSettings();
    g_dirty = true;
}

void Wh_ModUninit() {
    g_stop = true;
    if (g_thread) {
        WaitForSingleObject(g_thread, 3000);
        CloseHandle(g_thread);
    }
    DeleteCriticalSection(&g_lock);
}
