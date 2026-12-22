// DesktopUI-owned confirmation dialog. The real controls remain keyboard and
// UI Automation accessible; no system action is performed by this code.
#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <algorithm>
#include <cstddef>

namespace {
constexpr int kContinue = 1001;
constexpr int kBody = 1002;
constexpr int kHeading = 1003;
constexpr int kKicker = 1004;
struct DialogState {
    const wchar_t* title;
    const wchar_t* message;
    bool light;
    bool contrast = false;
    UINT dpi = 96;
    HBRUSH background = nullptr;
    HFONT regular = nullptr, heading = nullptr, small_font = nullptr;
    COLORREF bg{}, text{}, muted{}, surface{}, line{}, accent{}, button_text{};
    HWND cancel = nullptr, proceed = nullptr;
    int px(int n) const { return MulDiv(n, static_cast<int>(dpi), 96); }
    ~DialogState() {
        if (background) DeleteObject(background);
        if (regular) DeleteObject(regular);
        if (heading) DeleteObject(heading);
        if (small_font) DeleteObject(small_font);
    }
};

HFONT font(UINT dpi, int points, int weight) {
    return CreateFontW(-MulDiv(points, static_cast<int>(dpi), 72), 0, 0, 0,
        weight, FALSE, FALSE, FALSE, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, DEFAULT_PITCH | FF_DONTCARE, L"Segoe UI");
}

HWND child(HWND parent, const wchar_t* cls, const wchar_t* text, DWORD style,
           int id, int x, int y, int w, int h, HFONT f) {
    HWND result = CreateWindowExW(0, cls, text, WS_CHILD | WS_VISIBLE | style,
        x, y, w, h, parent, reinterpret_cast<HMENU>(static_cast<INT_PTR>(id)),
        GetModuleHandleW(nullptr), nullptr);
    if (result && f) SendMessageW(result, WM_SETFONT, reinterpret_cast<WPARAM>(f), FALSE);
    return result;
}

void palette(DialogState& d) {
    HIGHCONTRASTW hc{};
    hc.cbSize = sizeof(hc);
    d.contrast = SystemParametersInfoW(SPI_GETHIGHCONTRAST, sizeof(hc), &hc, 0)
        && (hc.dwFlags & HCF_HIGHCONTRASTON);
    if (d.contrast) {
        d.bg = GetSysColor(COLOR_WINDOW);
        d.text = d.muted = GetSysColor(COLOR_WINDOWTEXT);
        d.surface = GetSysColor(COLOR_BTNFACE);
        d.line = GetSysColor(COLOR_BTNTEXT);
        d.accent = GetSysColor(COLOR_HIGHLIGHT);
        d.button_text = GetSysColor(COLOR_HIGHLIGHTTEXT);
    } else if (d.light) {
        d.bg = RGB(250, 251, 253); d.text = RGB(26, 30, 40);
        d.muted = RGB(81, 91, 107); d.surface = RGB(237, 240, 246);
        d.line = RGB(196, 205, 219); d.accent = RGB(32, 88, 190);
        d.button_text = RGB(255, 255, 255);
    } else {
        d.bg = RGB(25, 28, 35); d.text = RGB(240, 243, 249);
        d.muted = RGB(174, 184, 200); d.surface = RGB(42, 47, 57);
        d.line = RGB(79, 89, 107); d.accent = RGB(93, 149, 249);
        d.button_text = RGB(15, 23, 40);
    }
    d.background = CreateSolidBrush(d.bg);
}

// Use a native dialog manager for owner disabling, modal keyboard routing,
// Escape, window close, and owner restoration. Cancel is the default action.
INT_PTR CALLBACK dialog_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    auto* d = reinterpret_cast<DialogState*>(GetWindowLongPtrW(hwnd, DWLP_USER));
    if (msg == WM_INITDIALOG) {
        d = reinterpret_cast<DialogState*>(lp);
        if (!d) { EndDialog(hwnd, IDCANCEL); return TRUE; }
        SetWindowLongPtrW(hwnd, DWLP_USER, reinterpret_cast<LONG_PTR>(d));
        const UINT dpi = GetDpiForWindow(hwnd);
        if (dpi) d->dpi = dpi;
        palette(*d);
        d->regular = font(d->dpi, 11, FW_NORMAL);
        d->heading = font(d->dpi, 17, FW_SEMIBOLD);
        d->small_font = font(d->dpi, 10, FW_SEMIBOLD);
        if (!d->regular || !d->heading || !d->small_font || !d->background) { EndDialog(hwnd, IDCANCEL); return TRUE; }
        SetWindowTextW(hwnd, L"DesktopUI \u2013 Confirmation");

        MONITORINFO mon{};
        mon.cbSize = sizeof(mon);
        HWND owner = GetWindow(hwnd, GW_OWNER);
        if (!GetMonitorInfoW(MonitorFromWindow(owner ? owner : hwnd, MONITOR_DEFAULTTONEAREST), &mon)) {
            EndDialog(hwnd, IDCANCEL); return TRUE;
        }
        const RECT work = mon.rcWork;
        const int margin = d->px(22);
        const int width = std::min(d->px(510), static_cast<int>(work.right - work.left) - d->px(36));
        const int max_height = std::min(d->px(530), static_cast<int>(work.bottom - work.top) - d->px(70));
        if (width < d->px(300) || max_height < d->px(220)) {
            EndDialog(hwnd, IDCANCEL); return TRUE;
        }
        const int inner = width - 2 * margin;
        HDC dc = GetDC(hwnd);
        if (!dc) { EndDialog(hwnd, IDCANCEL); return TRUE; }
        HGDIOBJ old = SelectObject(dc, d->heading);
        RECT title_rect{0, 0, inner, 0};
        DrawTextW(dc, d->title, -1, &title_rect, DT_WORDBREAK | DT_CALCRECT | DT_NOPREFIX);
        SelectObject(dc, d->regular);
        RECT body_rect{0, 0, inner - d->px(12), 0};
        DrawTextW(dc, d->message, -1, &body_rect, DT_WORDBREAK | DT_CALCRECT | DT_NOPREFIX | DT_EDITCONTROL);
        if (old) SelectObject(dc, old);
        ReleaseDC(hwnd, dc);
        const int title_height = std::clamp(static_cast<int>(title_rect.bottom) + d->px(5), d->px(30), d->px(70));
        const int body_y = margin + d->px(26) + title_height + d->px(14);
        const int footer = d->px(76);
        const int body_max = max_height - body_y - footer;
        if (body_max < d->px(74)) { EndDialog(hwnd, IDCANCEL); return TRUE; }
        const int body_height = std::clamp(static_cast<int>(body_rect.bottom) + d->px(16), d->px(74), body_max);
        const int height = body_y + body_height + footer;
        RECT outer{0, 0, width, height};
        AdjustWindowRectEx(&outer, static_cast<DWORD>(GetWindowLongPtrW(hwnd, GWL_STYLE)),
            FALSE, static_cast<DWORD>(GetWindowLongPtrW(hwnd, GWL_EXSTYLE)));
        const int full_w = outer.right - outer.left, full_h = outer.bottom - outer.top;
        SetWindowPos(hwnd, HWND_TOPMOST, work.left + (work.right - work.left - full_w) / 2,
            work.top + (work.bottom - work.top - full_h) / 2, full_w, full_h, SWP_NOACTIVATE);

        HWND kicker = child(hwnd, L"STATIC", L"REVIEW BEFORE CONTINUING", SS_NOPREFIX,
            kKicker, margin, margin, inner, d->px(23), d->small_font);
        HWND heading = child(hwnd, L"STATIC", d->title, SS_NOPREFIX,
            kHeading, margin, margin + d->px(26), inner, title_height, d->heading);
        HWND body = child(hwnd, L"EDIT", d->message,
            WS_TABSTOP | WS_VSCROLL | ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL | ES_LEFT,
            kBody, margin, body_y, inner, body_height, d->regular);
        const int bh = d->px(40), bw = d->px(120);
        const int button_y = height - margin - bh;
        d->cancel = child(hwnd, L"BUTTON", L"Cancel", WS_TABSTOP | BS_OWNERDRAW,
            IDCANCEL, width - margin - 2 * bw - d->px(10), button_y, bw, bh, d->regular);
        d->proceed = child(hwnd, L"BUTTON", L"Continue", WS_TABSTOP | BS_OWNERDRAW,
            kContinue, width - margin - bw, button_y, bw, bh, d->regular);
        if (!d->background || !kicker || !heading || !body || !d->cancel || !d->proceed) {
            EndDialog(hwnd, IDCANCEL); return TRUE;
        }
        // Avoid the readonly edit auto-selecting the message or defaulting to approval.
        SendMessageW(body, EM_SETSEL, 0, 0);
        SendMessageW(hwnd, DM_SETDEFID, IDCANCEL, 0);
        SetFocus(d->cancel);
        return FALSE;
    }
    if (!d) return FALSE;
    switch (msg) {
        case WM_CTLCOLORDLG:
            return reinterpret_cast<INT_PTR>(d->background);
        case WM_CTLCOLORSTATIC:
        case WM_CTLCOLOREDIT: {
            HDC dc = reinterpret_cast<HDC>(wp);
            const int id = GetDlgCtrlID(reinterpret_cast<HWND>(lp));
            SetTextColor(dc, id == kKicker ? d->muted : d->text);
            SetBkColor(dc, d->bg);
            return reinterpret_cast<INT_PTR>(d->background);
        }
        case WM_DRAWITEM: {
            auto* item = reinterpret_cast<DRAWITEMSTRUCT*>(lp);
            if (!item || item->CtlType != ODT_BUTTON) return FALSE;
            const bool affirmative = item->CtlID == kContinue;
            const bool pressed = (item->itemState & ODS_SELECTED) != 0;
            COLORREF fill = affirmative ? d->accent : d->surface;
            if (pressed && !d->contrast) {
                fill = RGB(GetRValue(fill) * 9 / 10, GetGValue(fill) * 9 / 10, GetBValue(fill) * 9 / 10);
            }
            FillRect(item->hDC, &item->rcItem, d->background);
            HBRUSH brush = CreateSolidBrush(fill);
            HPEN pen = CreatePen(PS_SOLID, 1, affirmative ? d->accent : d->line);
            if (brush && pen) {
                HGDIOBJ old_brush = SelectObject(item->hDC, brush);
                HGDIOBJ old_pen = SelectObject(item->hDC, pen);
                const RECT& r = item->rcItem;
                RoundRect(item->hDC, r.left, r.top, r.right, r.bottom, d->px(12), d->px(12));
                SelectObject(item->hDC, old_pen);
                SelectObject(item->hDC, old_brush);
            }
            if (brush) DeleteObject(brush);
            if (pen) DeleteObject(pen);
            wchar_t caption[32]{};
            GetWindowTextW(item->hwndItem, caption, 32);
            auto old_font = SelectObject(item->hDC, d->regular);
            SetTextColor(item->hDC, affirmative ? d->button_text : d->text);
            SetBkMode(item->hDC, TRANSPARENT);
            RECT label = item->rcItem;
            DrawTextW(item->hDC, caption, -1, &label, DT_SINGLELINE | DT_CENTER | DT_VCENTER);
            if (old_font) SelectObject(item->hDC, old_font);
            if (item->itemState & ODS_FOCUS) {
                RECT focus = item->rcItem;
                InflateRect(&focus, -d->px(4), -d->px(4));
                DrawFocusRect(item->hDC, &focus);
            }
            return TRUE;
        }
        case WM_COMMAND:
            if (LOWORD(wp) == IDCANCEL || LOWORD(wp) == IDOK) {
                EndDialog(hwnd, IDCANCEL);
                return TRUE;
            }
            if (LOWORD(wp) == kContinue && HIWORD(wp) == BN_CLICKED
                && reinterpret_cast<HWND>(lp) == d->proceed) {
                EndDialog(hwnd, kContinue);
                return TRUE;
            }
            break;
        case WM_CLOSE:
            EndDialog(hwnd, IDCANCEL);
            return TRUE;
    }
    return FALSE;
}
} // namespace

extern "C" int cd_confirm_action(HWND owner, const wchar_t* title, const wchar_t* message, int light) {
    if (!title || !message || !IsWindow(owner)) return 0;
    struct alignas(4) Template {
        DLGTEMPLATE dlg{};
        WORD menu = 0, window_class = 0, title = 0;
    } t;
    static_assert(offsetof(Template, menu) == sizeof(DLGTEMPLATE), "Unexpected dialog layout");
    t.dlg.style = WS_POPUP | WS_CAPTION | WS_SYSMENU | DS_MODALFRAME;
    t.dlg.dwExtendedStyle = WS_EX_DLGMODALFRAME;
    t.dlg.cx = 270; t.dlg.cy = 160;
    DialogState d{};
    d.title = title; d.message = message; d.light = light != 0;
    const INT_PTR result = DialogBoxIndirectParamW(GetModuleHandleW(nullptr), &t.dlg,
        owner, dialog_proc, reinterpret_cast<LPARAM>(&d));
    return result == kContinue ? 1 : 0;
}