#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <windowsx.h>
#include <d3d11.h>
#include <dxgi1_2.h>
#include <d2d1_1.h>
#include <d2d1_1helper.h>
#include <dcomp.h>
#include <dwrite.h>
#include <wrl/client.h>

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <cstring>
#include <cwchar>
#pragma comment(lib, "gdi32.lib")
#include <cstdint>
#include <memory>
#include <string>
#include <utility>
#include <vector>

using Microsoft::WRL::ComPtr;

// Keep in sync with #[repr(C)] NativeItem in src/ui/top_bar.rs.
struct Item {
    int action;
    int left;
    int right;
    wchar_t text[64];
    int charge;
    std::uint32_t battery_flags;
    wchar_t artist[64];
};
static_assert(sizeof(Item) == 276 && offsetof(Item, text) == 12 &&
              offsetof(Item, charge) == 140 && offsetof(Item, battery_flags) == 144 && offsetof(Item, artist) == 148);

constexpr std::uint32_t BATTERY_INSIDE = 1;
constexpr std::uint32_t BATTERY_CHARGING = 2;
constexpr std::uint32_t BATTERY_AC = 4;
constexpr std::uint32_t BATTERY_ABSENT = 8;
constexpr float BATTERY_WIDTH = 56.f;
constexpr float BATTERY_PERCENT_WIDTH = 42.f;
constexpr int BATTERY_ACTION = 6;
constexpr int BATTERY_RIGHT_CLICK = 9;
constexpr int MEDIA_OPEN = 10;
constexpr int MEDIA_PREVIOUS = 11;
constexpr int MEDIA_NEXT = 12;
constexpr int MEDIA_PLAY = 13;
constexpr int MEDIA_PAUSE = 14;
constexpr int MEDIA_RETURN = 15; // click result, not a drawable item
constexpr std::uint32_t MEDIA_DETAILS = 16;
constexpr float MEDIA_COVER_SIZE = 24.f;
constexpr float MEDIA_TEXT_INSET = 34.f;

int itemSlot(int action) {
    return action == 5 ? 0 : (action >= MEDIA_OPEN && action <= MEDIA_PAUSE ? 2 : 1);
}

namespace {
struct ArtworkPixels {
    int width = 0, height = 0;
    std::vector<std::uint8_t> rgba;

    bool update(const std::uint8_t* pixels, size_t bytes, int w, int h) {
        if (!pixels || w <= 0 || h <= 0 || w > 256 || h > 256 ||
            bytes != static_cast<size_t>(w) * static_cast<size_t>(h) * 4) {
            if (rgba.empty()) return false;
            rgba.clear();
            width = height = 0;
            return true;
        }
        if (width == w && height == h && rgba.size() == bytes &&
            std::memcmp(rgba.data(), pixels, bytes) == 0) return false;
        rgba.assign(pixels, pixels + bytes);
        width = w;
        height = h;
        return true;
    }

    // The media worker supplies premultiplied RGBA; Direct2D uses BGRA.
    // Swapping red/blue preserves the premultiplied alpha without conversion.
    std::vector<std::uint8_t> bgra() const {
        auto result = rgba;
        for (size_t i = 0; i < result.size(); i += 4)
            std::swap(result[i], result[i + 2]);
        return result;
    }
};

struct Bar {
    HWND hwnd = nullptr;
    std::intptr_t monitor;
    int slot;
    int x, y, w, h;
    // Keep a small bounded queue so consecutive clicks between Rust frames
    // are processed in order, including a left and right click on the battery.
    int pendingClicks[8]{};
    int pendingCount = 0;
    int pressed = 0;
    int rightPressed = 0;
    bool seen = true;
    bool shown = false;
    bool dirty = true;
    std::vector<Item> items;
    ArtworkPixels artworkPixels;

    ComPtr<ID3D11Device> gpu;
    ComPtr<IDXGISwapChain1> swap;
    ComPtr<ID2D1DeviceContext> dc;
    ComPtr<ID2D1Bitmap1> bitmap, artworkBitmap;
    ComPtr<IDCompositionDevice> comp;
    ComPtr<IDCompositionTarget> target;
    ComPtr<IDCompositionVisual> visual;
    ComPtr<IDWriteFactory> fonts;
    ComPtr<IDWriteTextFormat> format, batteryFormat, outsideFormat, mediaTitleFormat, mediaArtistFormat;
    ComPtr<ID2D1SolidColorBrush> white, shadow, green, red, track, muted, mutedGreen, mutedRed, artistInk;
    ComPtr<ID2D1PathGeometry> bolt;

    Bar(std::intptr_t display, int part, int left, int top, int width, int height)
        : monitor(display), slot(part), x(left), y(top), w(width), h(height) {}
    ~Bar() {
        if (hwnd) DestroyWindow(hwnd);
    }

    void queueClick(int action) {
        if (pendingCount < 8) pendingClicks[pendingCount++] = action;
    }

    int takeClick() {
        if (!pendingCount) return 0;
        const int action = pendingClicks[0];
        --pendingCount;
        for (int i = 0; i < pendingCount; ++i) pendingClicks[i] = pendingClicks[i + 1];
        return action;
    }

    const Item* itemAt(int px, int py) const {
        if (py < 0 || py >= h || px < 0 || px >= w) return nullptr;
        for (const auto& item : items) {
            if (px >= item.left && px < item.right) return &item;
        }
        return nullptr;
    }

    int actionAt(int px, int py) const {
        const auto* item = itemAt(px, py);
        return item ? item->action : 0;
    }
};

thread_local std::vector<std::unique_ptr<Bar>> bars;

LRESULT CALLBACK barProc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    if (msg == WM_NCCREATE) {
        auto* create = reinterpret_cast<CREATESTRUCTW*>(lp);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(create->lpCreateParams));
    }
    auto* bar = reinterpret_cast<Bar*>(GetWindowLongPtrW(hwnd, GWLP_USERDATA));
    switch (msg) {
    case WM_MOUSEACTIVATE:
        return MA_NOACTIVATE;
    case WM_SETCURSOR:
        if (LOWORD(lp) == HTCLIENT) {
            POINT p{};
            if (bar && GetCursorPos(&p) && ScreenToClient(hwnd, &p)) {
                SetCursor(LoadCursorW(nullptr, bar->actionAt(p.x, p.y) ? MAKEINTRESOURCEW(32649) : MAKEINTRESOURCEW(32512)));
                return TRUE;
            }
        }
        break;
    case WM_ERASEBKGND:
        return 1;
    case WM_PAINT: {
        // DirectComposition owns all visible pixels. Never paint a GDI background.
        PAINTSTRUCT paint{};
        BeginPaint(hwnd, &paint);
        EndPaint(hwnd, &paint);
        return 0;
    }
    case WM_NCHITTEST: {
        POINT p{GET_X_LPARAM(lp), GET_Y_LPARAM(lp)};
        if (bar && ScreenToClient(hwnd, &p) && bar->itemAt(p.x, p.y))
            return HTCLIENT;
        return HTTRANSPARENT;
    }
    case WM_LBUTTONDOWN:
        if (bar) {
            bar->pressed = bar->actionAt(GET_X_LPARAM(lp), GET_Y_LPARAM(lp));
            TRACKMOUSEEVENT track{sizeof(TRACKMOUSEEVENT), TME_LEAVE, hwnd, 0};
            TrackMouseEvent(&track);
        }
        return 0;
    case WM_LBUTTONUP:
        if (bar) {
            const int action = bar->actionAt(GET_X_LPARAM(lp), GET_Y_LPARAM(lp));
            if (action && action == bar->pressed) bar->queueClick(action);
            bar->pressed = 0;
        }
        return 0;
    case WM_RBUTTONDOWN:
        if (bar) {
            const int action = bar->actionAt(GET_X_LPARAM(lp), GET_Y_LPARAM(lp));
            bar->rightPressed = action == BATTERY_ACTION ? BATTERY_RIGHT_CLICK :
                (itemSlot(action) == 2 ? MEDIA_RETURN : 0);
            if (bar->rightPressed) {
                TRACKMOUSEEVENT track{sizeof(TRACKMOUSEEVENT), TME_LEAVE, hwnd, 0};
                TrackMouseEvent(&track);
            }
        }
        return 0;
    case WM_RBUTTONUP:
        if (bar) {
            const int action = bar->actionAt(GET_X_LPARAM(lp), GET_Y_LPARAM(lp));
            if ((bar->rightPressed == BATTERY_RIGHT_CLICK && action == BATTERY_ACTION) ||
                (bar->rightPressed == MEDIA_RETURN && itemSlot(action) == 2))
                bar->queueClick(bar->rightPressed);
            bar->rightPressed = 0;
        }
        return 0;
    case WM_CONTEXTMENU:
        // The battery and media player consume right clicks. No system menu.
        return 0;
    case WM_MOUSELEAVE:
    case WM_CANCELMODE:
    case WM_CAPTURECHANGED:
        if (bar) {
            bar->pressed = 0;
            bar->rightPressed = 0;
        }
        return 0;
    case WM_DPICHANGED:
        // Rust supplies the physical monitor coordinates on the next update.
        if (bar) bar->dirty = true;
        return 0;
    case WM_DISPLAYCHANGE:
        if (bar) bar->dirty = true;
        break;
    case WM_CLOSE:
        return 0;
    case WM_NCDESTROY:
        if (bar) bar->hwnd = nullptr;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        break;
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}

#define CHECK_HR(call) do { if (FAILED(call)) return false; } while (false)

// The caller may have a different thread DPI context from the HWND it
// creates. Keep creation, placement and bounds checks in physical pixels.
struct ScopedDpi {
    DPI_AWARENESS_CONTEXT previous =
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    ~ScopedDpi() { if (previous) SetThreadDpiAwarenessContext(previous); }
};

thread_local ComPtr<ID3D11Device> sharedGpu;

bool placeBar(Bar& b, int x, int y) {
    RECT bounds{}, client{};
    if (!GetWindowRect(b.hwnd, &bounds)) return false;
    if (bounds.left != x || bounds.top != y ||
        bounds.right - bounds.left != b.w || bounds.bottom - bounds.top != b.h) {
        if (!SetWindowPos(b.hwnd, HWND_TOPMOST, x, y, b.w, b.h,
                          SWP_NOACTIVATE | SWP_NOOWNERZORDER)) return false;
    }
    if (!GetWindowRect(b.hwnd, &bounds) || !GetClientRect(b.hwnd, &client) ||
        bounds.left != x || bounds.top != y ||
        bounds.right - bounds.left != b.w || bounds.bottom - bounds.top != b.h ||
        client.right - client.left != b.w || client.bottom - client.top != b.h)
        return false;
    b.x = x;
    b.y = y;
    return true;
}

// A tooltip uses a separate, reusable, non-activating layered GDI window.
// It never submits an egui viewport and remains click-through.
struct HoverTarget {
    HWND owner = nullptr;
    RECT rect{};
    std::wstring label;
};
struct HoverTip {
    HWND hwnd = nullptr;
    HFONT font = nullptr;
    HoverTarget candidate, active;
    ULONGLONG since = 0;
    bool shown = false;
    int paddingX = 0, paddingY = 0, lineHeight = 0;
    std::vector<std::wstring> lines;
    ~HoverTip() {
        if (hwnd) DestroyWindow(hwnd);
        if (font) DeleteObject(font);
    }
};
thread_local HoverTip hoverTip;

bool sameTarget(const HoverTarget& a, const HoverTarget& b) {
    return a.owner == b.owner && EqualRect(&a.rect, &b.rect) &&
           a.label == b.label;
}

void hideTip() {
    if (hoverTip.shown && hoverTip.hwnd) ShowWindow(hoverTip.hwnd, SW_HIDE);
    hoverTip.shown = false;
}

LRESULT CALLBACK tipProc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    if (msg == WM_MOUSEACTIVATE) return MA_NOACTIVATE;
    if (msg == WM_NCHITTEST) return HTTRANSPARENT;
    if (msg == WM_ERASEBKGND) return 1;
    if (msg == WM_PAINT) {
        PAINTSTRUCT ps{};
        HDC dc = BeginPaint(hwnd, &ps);
        RECT r{};
        GetClientRect(hwnd, &r);
        SetDCBrushColor(dc, RGB(31, 34, 40));
        FillRect(dc, &r, reinterpret_cast<HBRUSH>(GetStockObject(DC_BRUSH)));
        auto old = SelectObject(dc, hoverTip.font ? reinterpret_cast<HGDIOBJ>(hoverTip.font) : GetStockObject(DEFAULT_GUI_FONT));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, RGB(246, 247, 250));
        RECT lineRect{r.left + hoverTip.paddingX, r.top + hoverTip.paddingY,
                      r.right - hoverTip.paddingX,
                      r.top + hoverTip.paddingY + hoverTip.lineHeight};
        const UINT align = hoverTip.lines.size() == 1 ? DT_CENTER : DT_LEFT;
        for (const auto& line : hoverTip.lines) {
            DrawTextW(dc, line.c_str(), static_cast<int>(line.size()), &lineRect,
                      DT_SINGLELINE | align | DT_VCENTER | DT_NOPREFIX);
            lineRect.top += hoverTip.lineHeight;
            lineRect.bottom += hoverTip.lineHeight;
        }
        SelectObject(dc, old);
        EndPaint(hwnd, &ps);
        return 0;
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}

// Preserve explicit line breaks. Wrap at spaces where possible, and split an
// unusually long unbroken name without splitting a UTF-16 surrogate pair.
template<class Fit>
std::vector<std::wstring> wrapTipText(const std::wstring& text, int width, Fit fit) {
    std::vector<std::wstring> lines;
    for (size_t start = 0; start < text.size();) {
        size_t end = text.find(L'\n', start);
        if (end == std::wstring::npos) end = text.size();
        if (start == end) lines.emplace_back();
        while (start < end) {
            const size_t remaining = end - start;
            size_t take = std::min(remaining, std::max<size_t>(1, fit(text.data() + start, remaining, width)));
            if (take < remaining && text[start + take - 1] >= 0xd800 &&
                text[start + take - 1] <= 0xdbff && text[start + take] >= 0xdc00 &&
                text[start + take] <= 0xdfff) {
                take = take > 1 ? take - 1 : 2;
            }
            if (take < remaining) {
                size_t cut = take;
                while (cut > 0 && text[start + cut - 1] != L' ') --cut;
                if (cut > 1) take = cut;
            }
            auto line = text.substr(start, take);
            while (!line.empty() && line.back() == L' ') line.pop_back();
            lines.push_back(std::move(line));
            start += take;
            while (start < end && text[start] == L' ') ++start;
        }
        if (end == text.size()) break;
        start = end + 1;
    }
    return lines;
}

bool showTip() {
    ScopedDpi dpi;
    auto& tip = hoverTip;
    if (!tip.hwnd) {
        WNDCLASSW wc{};
        wc.lpfnWndProc = tipProc;
        wc.hInstance = GetModuleHandleW(nullptr);
        wc.lpszClassName = L"DesktopUITopBarHoverLabel";
        if (!RegisterClassW(&wc) && GetLastError() != ERROR_CLASS_ALREADY_EXISTS) return false;
        tip.hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED,
            wc.lpszClassName, L"", WS_POPUP, 0, 0, 1, 1,
            nullptr, nullptr, wc.hInstance, nullptr);
        if (!tip.hwnd) return false;
        if (!SetLayeredWindowAttributes(tip.hwnd, 0, 255, LWA_ALPHA)) {
            DestroyWindow(tip.hwnd);
            tip.hwnd = nullptr;
            return false;
        }
    }
    const auto& a = tip.active.rect;
    const float scale = std::max(0.75f, (a.bottom - a.top) / 30.f);
    MONITORINFO mi{};
    mi.cbSize = sizeof(mi);
    const HMONITOR mon = MonitorFromRect(&a, MONITOR_DEFAULTTONEAREST);
    if (!GetMonitorInfoW(mon, &mi)) return false;
    const int monitorWidth = mi.rcMonitor.right - mi.rcMonitor.left;
    const int monitorHeight = mi.rcMonitor.bottom - mi.rcMonitor.top;
    if (monitorWidth <= 0 || monitorHeight <= 0) return false;
    const int margin = std::min({static_cast<int>(std::round(4.f * scale)),
                                 (monitorWidth - 1) / 2, (monitorHeight - 1) / 2});
    const int availableWidth = monitorWidth - 2 * margin;
    const int availableHeight = monitorHeight - 2 * margin;
    const int gap = static_cast<int>(std::round(5.f * scale));
    const int below = std::max(0, static_cast<int>(mi.rcMonitor.bottom - margin - a.bottom - gap));
    const int above = std::max(0, static_cast<int>(a.top - gap - mi.rcMonitor.top - margin));
    const int maxHeight = std::max(1, std::min(availableHeight, std::max(below, above)));
    tip.paddingX = std::min(static_cast<int>(std::round(10.f * scale)), (availableWidth - 1) / 2);
    tip.paddingY = std::min(static_cast<int>(std::round(5.f * scale)), (maxHeight - 1) / 2);
    const int fullTextWidth = availableWidth - 2 * tip.paddingX;
    const int preferredWidth = std::min(fullTextWidth, static_cast<int>(std::round(520.f * scale)));
    HFONT font = CreateFontW(-static_cast<int>(std::round(13.f * scale)), 0, 0, 0,
                            FW_MEDIUM, FALSE, FALSE, FALSE, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS,
                            CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, DEFAULT_PITCH, L"Segoe UI");
    if (tip.font) DeleteObject(tip.font);
    tip.font = font;
    HDC dc = GetDC(tip.hwnd);
    if (!dc) return false;
    auto old = SelectObject(dc, font ? reinterpret_cast<HGDIOBJ>(font) : GetStockObject(DEFAULT_GUI_FONT));
    int measuredWidth = 0;
    try {
        TEXTMETRICW metric{};
        GetTextMetricsW(dc, &metric);
        tip.lineHeight = std::max(static_cast<int>(std::round(17.f * scale)),
                                  static_cast<int>(metric.tmHeight + metric.tmExternalLeading));
        const auto fit = [dc](const wchar_t* text, size_t length, int width) -> size_t {
            SIZE size{};
            int count = 0;
            if (!GetTextExtentExPointW(dc, text, static_cast<int>(length), width, &count, nullptr, &size))
                return length;
            return static_cast<size_t>(std::max(0, count));
        };
        const size_t maxLines = static_cast<size_t>(std::max(1, (maxHeight - 2 * tip.paddingY) / tip.lineHeight));
        tip.lines = wrapTipText(tip.active.label, preferredWidth, fit);
        if (tip.lines.size() > maxLines && preferredWidth < fullTextWidth)
            tip.lines = wrapTipText(tip.active.label, fullTextWidth, fit);
        if (tip.lines.size() > maxLines) {
            tip.lines.resize(maxLines);
            tip.lines.back() = L"\u2026";
        }
        for (const auto& line : tip.lines) {
            SIZE size{};
            if (GetTextExtentPoint32W(dc, line.c_str(), static_cast<int>(line.size()), &size))
                measuredWidth = std::max(measuredWidth, static_cast<int>(size.cx));
        }
    } catch (...) {
        SelectObject(dc, old);
        ReleaseDC(tip.hwnd, dc);
        return false;
    }
    SelectObject(dc, old);
    ReleaseDC(tip.hwnd, dc);
    const int width = std::min(availableWidth, std::max(1, measuredWidth + 2 * tip.paddingX));
    const int height = std::min(maxHeight, std::max(
        static_cast<int>(tip.lines.size()) * tip.lineHeight + 2 * tip.paddingY,
        static_cast<int>(std::round(25.f * scale))));
    const int x = std::clamp(static_cast<int>(a.left + (a.right - a.left - width) / 2),
                             static_cast<int>(mi.rcMonitor.left) + margin,
                             static_cast<int>(mi.rcMonitor.right) - margin - width);
    const int y = std::clamp(height <= below ? static_cast<int>(a.bottom) + gap
                                            : static_cast<int>(a.top) - gap - height,
                             static_cast<int>(mi.rcMonitor.top) + margin,
                             static_cast<int>(mi.rcMonitor.bottom) - margin - height);
    if (!SetWindowPos(tip.hwnd, HWND_TOPMOST, x, y, width, height,
                      SWP_NOACTIVATE | SWP_NOOWNERZORDER)) return false;
    HRGN region = CreateRoundRectRgn(0, 0, width+1, height+1,
                                    static_cast<int>(8.f*scale), static_cast<int>(8.f*scale));
    if (region && !SetWindowRgn(tip.hwnd, region, FALSE)) DeleteObject(region);
    InvalidateRect(tip.hwnd, nullptr, FALSE);
    ShowWindow(tip.hwnd, SW_SHOWNOACTIVATE);
    UpdateWindow(tip.hwnd);
    tip.shown = IsWindowVisible(tip.hwnd) != FALSE;
    return tip.shown;
}

int finishTip() {
    auto& tip = hoverTip;
    if (!tip.candidate.owner) {
        hideTip();
        tip.active = {};
        return 0;
    }
    if (!sameTarget(tip.active, tip.candidate)) {
        hideTip();
        std::swap(tip.active, tip.candidate);
        tip.since = GetTickCount64();
    } else if (!tip.shown && GetTickCount64() - tip.since >= 400) {
        if (!showTip()) tip.since = GetTickCount64();
    }
    return 1;
}

bool deviceReady(const Bar& b) {
    return b.gpu && SUCCEEDED(b.gpu->GetDeviceRemovedReason());
}

bool init(Bar& b) {
    WNDCLASSW wc{};
    wc.lpfnWndProc = barProc;
    wc.hInstance = GetModuleHandleW(nullptr);
    wc.lpszClassName = L"DesktopUINativeTopBarBeta";
    if (!RegisterClassW(&wc) && GetLastError() != ERROR_CLASS_ALREADY_EXISTS)
        return false;

    // Leave the window hidden until the first transparent frame is ready.
    b.hwnd = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
        wc.lpszClassName, L"", WS_POPUP, b.x, b.y, b.w, b.h,
        nullptr, nullptr, wc.hInstance, &b);
    if (!b.hwnd) return false;

    auto createDevice = [&](D3D_DRIVER_TYPE type) {
        return D3D11CreateDevice(nullptr, type, nullptr, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                                 nullptr, 0, D3D11_SDK_VERSION,
                                 sharedGpu.ReleaseAndGetAddressOf(), nullptr, nullptr);
    };
    if (!sharedGpu || FAILED(sharedGpu->GetDeviceRemovedReason())) {
        if (FAILED(createDevice(D3D_DRIVER_TYPE_HARDWARE))) {
            CHECK_HR(createDevice(D3D_DRIVER_TYPE_WARP));
        }
    }
    b.gpu = sharedGpu;
    ComPtr<IDXGIDevice> dx;
    ComPtr<IDXGIAdapter> adapter;
    ComPtr<IDXGIFactory2> factory;
    CHECK_HR(b.gpu.As(&dx));
    CHECK_HR(dx->GetAdapter(&adapter));
    CHECK_HR(adapter->GetParent(IID_PPV_ARGS(factory.GetAddressOf())));

    DXGI_SWAP_CHAIN_DESC1 sd{};
    sd.Width = static_cast<UINT>(b.w);
    sd.Height = static_cast<UINT>(b.h);
    sd.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
    sd.SampleDesc.Count = 1;
    sd.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
    sd.BufferCount = 2;
    sd.Scaling = DXGI_SCALING_STRETCH;
    sd.SwapEffect = DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL;
    sd.AlphaMode = DXGI_ALPHA_MODE_PREMULTIPLIED;
    CHECK_HR(factory->CreateSwapChainForComposition(b.gpu.Get(), &sd, nullptr, &b.swap));

    ComPtr<ID2D1Factory1> d2;
    ComPtr<ID2D1Device> device;
    CHECK_HR(D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED,
                               __uuidof(ID2D1Factory1), nullptr,
                               reinterpret_cast<void**>(d2.GetAddressOf())));
    CHECK_HR(d2->CreateDevice(dx.Get(), &device));
    CHECK_HR(device->CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE, &b.dc));
    ComPtr<IDXGISurface> surface;
    CHECK_HR(b.swap->GetBuffer(0, IID_PPV_ARGS(surface.GetAddressOf())));
    D2D1_BITMAP_PROPERTIES1 props{};
    props.pixelFormat = {sd.Format, D2D1_ALPHA_MODE_PREMULTIPLIED};
    props.dpiX = props.dpiY = 96.0f;
    props.bitmapOptions = D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
    CHECK_HR(b.dc->CreateBitmapFromDxgiSurface(surface.Get(), &props, &b.bitmap));
    b.dc->SetTarget(b.bitmap.Get());
    // All item rectangles and swap-chain sizes are physical pixels.
    b.dc->SetDpi(96.f, 96.f);
    b.dc->SetUnitMode(D2D1_UNIT_MODE_PIXELS);
    b.dc->SetTransform(D2D1::Matrix3x2F::Identity());
    const auto bitmapSize = b.bitmap->GetPixelSize();
    if (bitmapSize.width != static_cast<UINT32>(b.w) ||
        bitmapSize.height != static_cast<UINT32>(b.h)) return false;
    b.dc->SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

    CHECK_HR(DCompositionCreateDevice(dx.Get(), IID_PPV_ARGS(b.comp.GetAddressOf())));
    CHECK_HR(b.comp->CreateTargetForHwnd(b.hwnd, TRUE, &b.target));
    CHECK_HR(b.comp->CreateVisual(&b.visual));
    CHECK_HR(b.visual->SetContent(b.swap.Get()));
    CHECK_HR(b.target->SetRoot(b.visual.Get()));

    CHECK_HR(DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                                 reinterpret_cast<IUnknown**>(b.fonts.GetAddressOf())));
    CHECK_HR(b.fonts->CreateTextFormat(
        L"Segoe UI", nullptr, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL, static_cast<float>(b.h) * 0.43f, L"en-us", &b.format));
    CHECK_HR(b.format->SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER));
    CHECK_HR(b.format->SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER));
    CHECK_HR(b.format->SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP));
    CHECK_HR(b.fonts->CreateTextFormat(
        L"Segoe UI", nullptr, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL, static_cast<float>(b.h) * 0.35f, L"en-us", &b.batteryFormat));
    CHECK_HR(b.batteryFormat->SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER));
    CHECK_HR(b.batteryFormat->SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER));
    CHECK_HR(b.batteryFormat->SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP));
    CHECK_HR(b.fonts->CreateTextFormat(
        L"Segoe UI", nullptr, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL, static_cast<float>(b.h) * 0.4f, L"en-us", &b.outsideFormat));
    CHECK_HR(b.outsideFormat->SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER));
    CHECK_HR(b.outsideFormat->SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER));
    CHECK_HR(b.outsideFormat->SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP));
    CHECK_HR(b.dc->CreateSolidColorBrush(D2D1::ColorF(1.f, 1.f, 1.f, 1.f), &b.white));
    CHECK_HR(b.dc->CreateSolidColorBrush(D2D1::ColorF(0.f, 0.f, 0.f, 0.85f), &b.shadow));
    CHECK_HR(b.dc->CreateSolidColorBrush(D2D1::ColorF(64.f/255.f, 217.f/255.f, 140.f/255.f, 1.f), &b.green));
    CHECK_HR(b.dc->CreateSolidColorBrush(D2D1::ColorF(246.f/255.f, 97.f/255.f, 105.f/255.f, 1.f), &b.red));
    CHECK_HR(b.dc->CreateSolidColorBrush(D2D1::ColorF(20.f/255.f, 28.f/255.f, 38.f/255.f, 1.f), &b.track));
    CHECK_HR(b.dc->CreateSolidColorBrush(D2D1::ColorF(65.f/255.f, 79.f/255.f, 96.f/255.f, 1.f), &b.muted));
    CHECK_HR(b.dc->CreateSolidColorBrush(D2D1::ColorF(23.f/255.f, 120.f/255.f, 80.f/255.f, 1.f), &b.mutedGreen));
    CHECK_HR(b.dc->CreateSolidColorBrush(D2D1::ColorF(150.f/255.f, 54.f/255.f, 68.f/255.f, 1.f), &b.mutedRed));
    if (b.slot == 2) {
        CHECK_HR(b.fonts->CreateTextFormat(
            L"Segoe UI", nullptr, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL, static_cast<float>(b.h) * 0.4f, L"en-us", &b.mediaTitleFormat));
        CHECK_HR(b.fonts->CreateTextFormat(
            L"Segoe UI", nullptr, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL, static_cast<float>(b.h) / 3.f, L"en-us", &b.mediaArtistFormat));
        for (auto* format : {b.mediaTitleFormat.Get(), b.mediaArtistFormat.Get()}) {
            CHECK_HR(format->SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING));
            CHECK_HR(format->SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER));
            CHECK_HR(format->SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP));
        }
        CHECK_HR(b.dc->CreateSolidColorBrush(D2D1::ColorF(224.f/255.f, 227.f/255.f, 234.f/255.f, 1.f), &b.artistInk));
    }
    // Cache the filled lightning geometry in normalized 30-DIP coordinates.
    CHECK_HR(static_cast<ID2D1Factory*>(d2.Get())->CreatePathGeometry(b.bolt.GetAddressOf()));
    ComPtr<ID2D1GeometrySink> sink;
    CHECK_HR(b.bolt->Open(sink.GetAddressOf()));
    sink->BeginFigure(D2D1::Point2F(49.f, -7.f), D2D1_FIGURE_BEGIN_FILLED);
    const D2D1_POINT_2F points[] = {
        D2D1::Point2F(44.f, .5f), D2D1::Point2F(48.f, .5f),
        D2D1::Point2F(46.f, 7.f), D2D1::Point2F(53.f, -1.f), D2D1::Point2F(49.f, -1.f)
    };
    sink->AddLines(points, 5);
    sink->EndFigure(D2D1_FIGURE_END_CLOSED);
    CHECK_HR(sink->Close());
    return placeBar(b, b.x, b.y);
}

// Coordinates are relative to the center of a 30-DIP bar. Use geometry
// instead of font glyphs so the controls do not depend on an icon font.
void drawIcon(Bar& b, const Item& item, ID2D1Brush* brush, float outline) {
    const float scale = static_cast<float>(b.h) / 30.f;
    const float cx = (static_cast<float>(item.left) + static_cast<float>(item.right)) * .5f;
    auto pt = [&](float x, float y) {
        return D2D1::Point2F(cx + x * scale, (15.f + y) * scale);
    };
    auto line = [&](float x, float y, float u, float v, float width = 2.f) {
        b.dc->DrawLine(pt(x,y), pt(u,v), brush, (width + outline) * scale);
    };
    auto dot = [&](float x, float y, float radius) {
        const float r = (radius + outline * .5f) * scale;
        b.dc->FillEllipse(D2D1::Ellipse(pt(x,y), r, r), brush);
    };
    auto box = [&](float x, float y, float u, float v, float radius) {
        auto a = pt(x,y);
        auto z = pt(u,v);
        auto rect = D2D1::RectF(a.x, a.y, z.x, z.y);
        b.dc->DrawRoundedRectangle(D2D1::RoundedRect(rect, radius*scale, radius*scale),
                                   brush, (1.8f + outline)*scale);
    };
    switch (item.action) {
    case 1: // Control Center
        box(-9,-8,9,-2,3);
        box(-9,2,9,8,3);
        dot(-5,-5,1.6f);
        dot(5,5,1.6f);
        break;
    case 2: // Search
        b.dc->DrawEllipse(D2D1::Ellipse(pt(-2,-2), 6*scale, 6*scale),
                          brush, (2.2f+outline)*scale);
        line(2,2,8,8,2.7f);
        break;
    case 3:
    case 8: // Wi-Fi
        for (int ring = 1; ring <= 3; ++ring) {
            const float r = 4.7f * static_cast<float>(ring);
            auto prev = pt(-.72f*r, 7.f-.694f*r);
            for (int k = -7; k <= 8; ++k) {
                const float u = static_cast<float>(k)*.09f;
                auto next = pt(u*r, 7.f-r*std::sqrt(1.f-u*u));
                b.dc->DrawLine(prev, next, brush, (2.3f+outline)*scale);
                prev = next;
            }
        }
        dot(0,7,1.8f);
        if (item.action == 8) line(-9,-9,9,9);
        break;
    case MEDIA_PREVIOUS:
    case MEDIA_NEXT: {
        const float dir = item.action == MEDIA_PREVIOUS ? -1.f : 1.f;
        line(-dir*4,-6,-dir*4,6);
        line(-dir*4,-6,dir*5,0);
        line(-dir*4,6,dir*5,0);
        line(dir*7,-6,dir*7,6,2.f);
        break;
    }
    case MEDIA_PLAY:
    case 4: // Play
        line(-5,-7,-5,7);
        line(-5,-7,7,0);
        line(-5,7,7,0);
        break;
    case MEDIA_PAUSE:
    case 7: // Pause
        line(-4,-7,-4,7,4);
        line(4,-7,4,7,4);
        break;
    }
}

float batteryIconLeft(const Bar& b, const Item& item) {
    const float scale = static_cast<float>(b.h) / 30.f;
    return std::max(static_cast<float>(item.left),
                    static_cast<float>(item.right) - std::round(BATTERY_WIDTH * scale));
}

void drawBattery(Bar& b, const Item& item) {
    const float scale = static_cast<float>(b.h) / 30.f;
    const float iconLeft = batteryIconLeft(b, item);
    auto pt = [&](float x, float y) {
        return D2D1::Point2F(iconLeft + x * scale, (15.f + y) * scale);
    };
    auto rect = [&](float x, float y, float right, float bottom) {
        const auto a = pt(x,y);
        const auto z = pt(right,bottom);
        return D2D1::RectF(a.x,a.y,z.x,z.y);
    };
    const bool charging = (item.battery_flags & BATTERY_CHARGING) != 0;
    const bool ac = (item.battery_flags & BATTERY_AC) != 0;
    const bool inside = (item.battery_flags & (BATTERY_INSIDE | BATTERY_ABSENT)) != 0;
    const auto body = D2D1::RoundedRect(rect(3,-8,37,8), 4*scale, 4*scale);
    b.dc->FillRoundedRectangle(body, b.track.Get());
    b.dc->DrawRoundedRectangle(body, b.shadow.Get(), 2.6f*scale);
    if (item.charge > 0 && !(item.battery_flags & BATTERY_ABSENT)) {
        const float charge = static_cast<float>(std::clamp(item.charge, 0, 100))/100.f;
        ID2D1Brush* color = (charging || (ac && item.charge == 100))
            ? (inside ? b.mutedGreen.Get() : b.green.Get())
            : (!ac && item.charge <= 20
                ? (inside ? b.mutedRed.Get() : b.red.Get())
                : (inside ? b.muted.Get() : b.white.Get()));
        b.dc->FillRoundedRectangle(D2D1::RoundedRect(rect(5,-6,5+30.f*charge,6),
                                                     2*scale, 2*scale), color);
    }
    b.dc->DrawRoundedRectangle(body, b.white.Get(), 1.35f*scale);
    b.dc->FillRoundedRectangle(D2D1::RoundedRect(rect(38.15f,-3.1f,41.85f,3.1f),
                                                scale, scale), b.shadow.Get());
    b.dc->FillRoundedRectangle(D2D1::RoundedRect(rect(38.75f,-2.5f,41.25f,2.5f),
                                                scale, scale), b.white.Get());
    if (charging) {
        b.dc->SetTransform(D2D1::Matrix3x2F::Scale(scale, scale) *
                           D2D1::Matrix3x2F::Translation(iconLeft, b.h * .5f));
        b.dc->DrawGeometry(b.bolt.Get(), b.shadow.Get(), 2.f);
        b.dc->FillGeometry(b.bolt.Get(), b.green.Get());
        // Text and the following controls must be in local pixel coordinates.
        b.dc->SetTransform(D2D1::Matrix3x2F::Identity());
    }
}

// Update the GPU image only if the actual cover pixels change. Failure to
// create a cover bitmap is nonfatal; draw the neutral music-note tile instead.
void syncArtwork(Bar& b, const std::uint8_t* pixels, size_t bytes, int w, int h) {
    const bool wantsArt = b.slot == 2 && std::any_of(b.items.begin(), b.items.end(), [](const Item& i) {
        return i.action == MEDIA_OPEN && (i.battery_flags & MEDIA_DETAILS) != 0;
    });
    if (!wantsArt) { pixels = nullptr; bytes = 0; w = h = 0; }
    if (!b.artworkPixels.update(pixels, bytes, w, h)) return;
    b.artworkBitmap.Reset();
    if (!b.artworkPixels.rgba.empty()) {
        const auto bgra = b.artworkPixels.bgra();
        D2D1_BITMAP_PROPERTIES1 props{};
        props.pixelFormat = {DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED};
        props.dpiX = props.dpiY = 96.f;
        props.bitmapOptions = D2D1_BITMAP_OPTIONS_NONE;
        const auto size = D2D1::SizeU(static_cast<UINT32>(b.artworkPixels.width),
                                     static_cast<UINT32>(b.artworkPixels.height));
        const HRESULT result = b.dc->CreateBitmap(size, bgra.data(), size.width*4, &props,
                                                   b.artworkBitmap.GetAddressOf());
        if (FAILED(result)) b.artworkBitmap.Reset();
    }
    b.dirty = true;
}

bool trimmedLayout(Bar& b, const wchar_t* label, UINT32 length, IDWriteTextFormat* format,
                   float w, float h, ComPtr<IDWriteTextLayout>& out, bool preserveSource = false) {
    CHECK_HR(b.fonts->CreateTextLayout(label, length, format, w, h, &out));
    DWRITE_TRIMMING trim{};
    trim.granularity = DWRITE_TRIMMING_GRANULARITY_CHARACTER;
    // Preserve the playback app after the final attribution bullet when
    // the artist name must be shortened. Title trimming is unchanged.
    if (preserveSource && std::find(label, label + length, L'\u2022') != label + length) {
        trim.delimiter = 0x2022;
        trim.delimiterCount = 1;
    }
    ComPtr<IDWriteInlineObject> ellipsis;
    CHECK_HR(b.fonts->CreateEllipsisTrimmingSign(format, &ellipsis));
    CHECK_HR(out->SetTrimming(&trim, ellipsis.Get()));
    return true;
}

void drawMediaDetails(Bar& b, const Item& item, IDWriteTextLayout* title, IDWriteTextLayout* artist) {
    const float scale = static_cast<float>(b.h) / 30.f;
    const float side = MEDIA_COVER_SIZE * scale;
    const float left = static_cast<float>(item.left);
    const float right = static_cast<float>(item.right);
    const float coverX = left + 3.f * scale;
    const float coverY = (static_cast<float>(b.h)-side)*.5f;
    const auto cover = D2D1::RectF(coverX, coverY, coverX+side, coverY+side);
    const auto bounds = D2D1::RectF(left, 0.f, right, static_cast<float>(b.h));
    b.dc->PushAxisAlignedClip(bounds, D2D1_ANTIALIAS_MODE_ALIASED);
    b.dc->FillRoundedRectangle(D2D1::RoundedRect(cover, 4.f*scale, 4.f*scale), b.track.Get());
    if (b.artworkBitmap) {
        const auto size = b.artworkBitmap->GetPixelSize();
        if (size.width && size.height) {
            const float factor = side / static_cast<float>(std::max(size.width,size.height));
            const float imageW = size.width * factor, imageH = size.height * factor;
            const float x = coverX + (side-imageW)*.5f, y = coverY + (side-imageH)*.5f;
            const auto dest = D2D1::RectF(x,y,x+imageW,y+imageH);
            // Use the 96-DPI premultiplied bitmap as a source without distortion.
            static_cast<ID2D1RenderTarget*>(b.dc.Get())->DrawBitmap(
                b.artworkBitmap.Get(), &dest, 1.f, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, nullptr);
        }
    } else {
        const float cx = coverX+side*.5f, cy = coverY+side*.5f;
        auto pt = [&](float x,float y) { return D2D1::Point2F(cx+x*scale, cy+y*scale); };
        b.dc->FillEllipse(D2D1::Ellipse(pt(-2.5f,4.f),2.8f*scale,2.8f*scale), b.white.Get());
        b.dc->DrawLine(pt(0,4),pt(0,-6.5f),b.white.Get(),1.7f*scale);
        b.dc->DrawLine(pt(0,-6.5f),pt(5,-3.8f),b.white.Get(),1.7f*scale);
    }
    const float textX = left + MEDIA_TEXT_INSET * scale;
    auto line = [&](IDWriteTextLayout* layout, float y, ID2D1Brush* ink) {
        if (!layout) return;
        const auto clip = D2D1::RectF(textX-1.f*scale, y, right-3.f*scale, y+14.f*scale);
        b.dc->PushAxisAlignedClip(clip, D2D1_ANTIALIAS_MODE_ALIASED);
        for (float offset : {-0.8f*scale,0.8f*scale}) {
            b.dc->DrawTextLayout(D2D1::Point2F(textX+offset,y),layout,b.shadow.Get(),D2D1_DRAW_TEXT_OPTIONS_NONE);
            b.dc->DrawTextLayout(D2D1::Point2F(textX,y+offset),layout,b.shadow.Get(),D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
        b.dc->DrawTextLayout(D2D1::Point2F(textX,y),layout,ink,D2D1_DRAW_TEXT_OPTIONS_CLIP);
        b.dc->PopAxisAlignedClip();
    };
    line(title, 1.f*scale, b.white.Get());
    line(artist, 15.f*scale, b.artistInk.Get());
    b.dc->PopAxisAlignedClip();
}

bool draw(Bar& b) {
    // Complete fallible layout work before opening the Direct2D drawing session.
    std::vector<ComPtr<IDWriteTextLayout>> layouts(b.items.size());
    std::vector<ComPtr<IDWriteTextLayout>> artistLayouts(b.items.size());
    for (size_t n = 0; n < b.items.size(); ++n) {
        const auto& item = b.items[n];
        UINT32 length = 0;
        while (length < 64 && item.text[length]) ++length;
        if (!length || item.right <= item.left) continue;
        float width = static_cast<float>(item.right) - static_cast<float>(item.left);
        auto* format = b.format.Get();
        if (item.action == MEDIA_OPEN && (item.battery_flags & MEDIA_DETAILS)) {
            const float scale = static_cast<float>(b.h) / 30.f;
            const float textWidth = width - (MEDIA_TEXT_INSET + 4.f) * scale;
            if (textWidth <= 0.f || !b.mediaTitleFormat || !b.mediaArtistFormat) return false;
            if (!trimmedLayout(b, item.text, length, b.mediaTitleFormat.Get(), textWidth,
                               14.f*scale, layouts[n])) return false;
            UINT32 artistLen = 0;
            while (artistLen < 64 && item.artist[artistLen]) ++artistLen;
            if (artistLen && !trimmedLayout(b, item.artist, artistLen, b.mediaArtistFormat.Get(),
                                            textWidth, 14.f*scale, artistLayouts[n], true)) return false;
            continue;
        }
        if (item.action == BATTERY_ACTION) {
            const float scale = static_cast<float>(b.h) / 30.f;
            const bool inside = (item.battery_flags & (BATTERY_INSIDE | BATTERY_ABSENT)) != 0;
            width = (inside ? 34.f : BATTERY_PERCENT_WIDTH) * scale;
            format = inside ? b.batteryFormat.Get() : b.outsideFormat.Get();
        } else if (item.action != 0 && item.action != 5 && item.action != MEDIA_OPEN) {
            continue;
        }
        CHECK_HR(b.fonts->CreateTextLayout(item.text, length, format, width,
                                           static_cast<float>(b.h), &layouts[n]));
        if (item.action == MEDIA_OPEN) {
            DWRITE_TRIMMING trim{};
            trim.granularity = DWRITE_TRIMMING_GRANULARITY_CHARACTER;
            ComPtr<IDWriteInlineObject> ellipsis;
            CHECK_HR(b.fonts->CreateEllipsisTrimmingSign(format, &ellipsis));
            CHECK_HR(layouts[n]->SetTrimming(&trim, ellipsis.Get()));
        }
    }

    b.dc->SetDpi(96.f, 96.f);
    b.dc->SetUnitMode(D2D1_UNIT_MODE_PIXELS);
    b.dc->SetTransform(D2D1::Matrix3x2F::Identity());
    b.dc->BeginDraw();
    b.dc->Clear(D2D1::ColorF(0.f, 0.f, 0.f, 0.f));
    for (size_t n = 0; n < layouts.size(); ++n) {
        const auto& item = b.items[n];
        if (item.action == MEDIA_OPEN && (item.battery_flags & MEDIA_DETAILS)) {
            drawMediaDetails(b, item, layouts[n].Get(), artistLayouts[n].Get());
            continue;
        }
        if (item.action == BATTERY_ACTION) {
            drawBattery(b, item);
        } else if (item.action != 0 && item.action != 5 && item.action != MEDIA_OPEN) {
            drawIcon(b, item, b.shadow.Get(), 1.8f);
            drawIcon(b, item, b.white.Get(), 0.f);
        }
        auto* layout = layouts[n].Get();
        if (!layout) continue;
        float left = static_cast<float>(item.left);
        if (item.action == BATTERY_ACTION) {
            const bool inside = (item.battery_flags & (BATTERY_INSIDE | BATTERY_ABSENT)) != 0;
            if (inside) left = batteryIconLeft(b, item) + 3.f * static_cast<float>(b.h) / 30.f;
        }
        const float outline = static_cast<float>(b.h) / 30.f;
        if (item.action == MEDIA_OPEN) {
            b.dc->PushAxisAlignedClip(D2D1::RectF(static_cast<float>(item.left), 0.f,
                static_cast<float>(item.right), static_cast<float>(b.h)), D2D1_ANTIALIAS_MODE_ALIASED);
        }
        if (item.action == BATTERY_ACTION) {
            b.dc->DrawTextLayout(D2D1::Point2F(left, .75f * outline), layout,
                                 b.shadow.Get(), D2D1_DRAW_TEXT_OPTIONS_NONE);
        } else for (float offset : {-outline, outline}) {
            b.dc->DrawTextLayout(D2D1::Point2F(left+offset, 0.f), layout, b.shadow.Get(),
                                 D2D1_DRAW_TEXT_OPTIONS_NONE);
            b.dc->DrawTextLayout(D2D1::Point2F(left, offset), layout, b.shadow.Get(),
                                 D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
        b.dc->DrawTextLayout(D2D1::Point2F(left, 0.f), layout, b.white.Get(),
                             D2D1_DRAW_TEXT_OPTIONS_CLIP);
        if (item.action == MEDIA_OPEN) b.dc->PopAxisAlignedClip();
    }
    CHECK_HR(b.dc->EndDraw());
    CHECK_HR(b.swap->Present(1, 0));
    CHECK_HR(b.comp->Commit());
    b.dirty = false;
    return true;
}
#undef CHECK_HR
} // namespace

extern "C" void cd_bar_begin() {
    for (auto& bar : bars) bar->seen = false;
    hoverTip.candidate.owner = nullptr;
    hoverTip.candidate.rect = {};
    hoverTip.candidate.label.clear();
}

extern "C" void cd_bar_offer_tooltip(std::intptr_t owner, std::intptr_t monitor, int slot,
                                      int left, int top, int right, int bottom,
                                      const wchar_t* label, size_t labelLength) {
    if (!label || labelLength == 0 || labelLength > 16384 || hoverTip.candidate.owner ||
        (GetAsyncKeyState(VK_LBUTTON) & 0x8000) || (GetAsyncKeyState(VK_RBUTTON) & 0x8000))
        return;
    ScopedDpi dpi;
    POINT point{};
    RECT r{left, top, right, bottom};
    if (!GetCursorPos(&point) || !PtInRect(&r, point)) return;
    HWND hwnd = reinterpret_cast<HWND>(owner);
    if (!hwnd) {
        auto it = std::find_if(bars.begin(), bars.end(), [=](const auto& bar) {
            return bar->monitor == monitor && bar->slot == slot && bar->seen && bar->shown;
        });
        if (it == bars.end()) return;
        hwnd = (*it)->hwnd;
    }
    if (!IsWindowVisible(hwnd)) return;
    RECT actual{};
    if (!GetWindowRect(hwnd, &actual) || !PtInRect(&actual, point)) return;
    const HWND hit = WindowFromPoint(point);
    // A compatibility viewport uses a color key. Transparent pixels within
    // its registered item region may hit the desktop instead. Allow that,
    // but never cover another topmost popup with a misleading hover label.
    if (hit != hwnd && (!owner || (hit &&
        (GetWindowLongPtrW(hit, GWL_EXSTYLE) & WS_EX_TOPMOST)))) return;
    try {
        hoverTip.candidate.label.assign(label, labelLength);
    } catch (...) {
        return;
    }
    hoverTip.candidate.owner = hwnd;
    hoverTip.candidate.rect = r;
}

extern "C" int cd_bar_end() {
    bars.erase(std::remove_if(bars.begin(), bars.end(),
                              [](const auto& bar) { return !bar->seen; }), bars.end());
    if (bars.empty()) sharedGpu.Reset();
    return finishTip();
}

// If any composition target fails, retire all targets for that monitor.
extern "C" void cd_bar_abort_monitor(std::intptr_t monitor) {
    bars.erase(std::remove_if(bars.begin(), bars.end(), [=](const auto& bar) {
        return bar->monitor == monitor;
    }), bars.end());
    if (bars.empty()) sharedGpu.Reset();
}

// Return -1 for the Rust compatibility renderer, 0 for idle, or an action ID.
extern "C" int cd_bar_update(std::intptr_t monitor, int slot, int x, int y, int w, int h,
                             int visible, const Item* items, int count,
                             const std::uint8_t* artwork = nullptr, size_t artworkBytes = 0,
                             int artworkWidth = 0, int artworkHeight = 0) {
    try {
        ScopedDpi dpi;
        if (w <= 0 || h <= 0 || count <= 0 || count > 16 || !items || (slot < 0 || slot > 2))
            return -1;
        for (int i = 0; i < count; ++i) {
            const auto& item = items[i];
            if (item.left < 0 || item.right > w || item.left >= item.right ||
                item.action < 0 || item.action > MEDIA_PAUSE ||
                item.action == BATTERY_RIGHT_CLICK || itemSlot(item.action) != slot)
                return -1;
            for (int j = 0; j < i; ++j) {
                if (item.left < items[j].right && item.right > items[j].left) return -1;
            }
        }
        if (slot == 1 && !std::any_of(items, items+count, [](const Item& i) {
            return i.action == 1;
        })) return -1;
        if (slot == 2 && !std::any_of(items, items+count, [](const Item& i) {
            return i.action == MEDIA_OPEN;
        })) return -1;

        auto it = std::find_if(bars.begin(), bars.end(), [=](const auto& bar) {
            return bar->monitor == monitor && bar->slot == slot;
        });
        if (!visible) {
            if (it != bars.end()) {
                Bar& b = **it;
                b.seen = true;
                b.pendingCount = 0;
                b.pressed = 0;
                b.rightPressed = 0;
                if (b.shown) ShowWindow(b.hwnd, SW_HIDE);
                b.shown = false;
                b.dirty = true;
            }
            return 0;
        }
        const bool replace = it != bars.end() &&
            (!(*it)->hwnd || (*it)->w != w || (*it)->h != h);
        if (replace || it == bars.end()) {
            // Prepare the replacement while hidden. Keep the previous target
            // alive until its replacement has a valid transparent frame.
            auto bar = std::make_unique<Bar>(monitor, slot, x, y, w, h);
            bar->items.assign(items, items+count);
            if (!init(*bar)) return -1;
            syncArtwork(*bar, artwork, artworkBytes, artworkWidth, artworkHeight);
            if (!draw(*bar)) return -1;
            if (replace) {
                ShowWindow(bar->hwnd, SW_SHOWNOACTIVATE);
                if (!IsWindowVisible(bar->hwnd)) return -1;
                bar->shown = true;
                // Preserve pending clicks when the percentage changes width.
                bar->pendingCount = (*it)->pendingCount;
                std::copy_n((*it)->pendingClicks, bar->pendingCount, bar->pendingClicks);
                *it = std::move(bar);
            } else {
                bars.push_back(std::move(bar));
                it = bars.end()-1;
            }
        }
        Bar& b = **it;
        b.seen = true;
        if (!placeBar(b, x, y) || !deviceReady(b)) return -1;
        const size_t size = static_cast<size_t>(count);
        if (b.items.size() != size ||
            std::memcmp(b.items.data(), items, size * sizeof(Item)) != 0) {
            b.items.assign(items, items + size);
            b.dirty = true;
        }
        syncArtwork(b, artwork, artworkBytes, artworkWidth, artworkHeight);
        if (b.dirty && !draw(b)) return -1;
        if (!b.shown || !IsWindowVisible(b.hwnd)) {
            ShowWindow(b.hwnd, SW_SHOWNOACTIVATE);
            if (!IsWindowVisible(b.hwnd)) return -1;
            b.shown = true;
        }
        const int clicked = b.takeClick();
        const int target = clicked == BATTERY_RIGHT_CLICK ? BATTERY_ACTION :
                           clicked == MEDIA_RETURN ? MEDIA_OPEN : clicked;
        return std::any_of(b.items.begin(), b.items.end(), [target](const Item& i) {
            return i.action == target;
        }) ? clicked : 0;
    } catch (...) {
        // Do not unwind across Rust's C ABI. Rust retires both surfaces
        // before displaying the compatibility renderer.
        cd_bar_abort_monitor(monitor);
        return -1;
    }
}