// Standard notification-area icon. No Explorer injection or shell replacement.
#include <windows.h>
#include <shellapi.h>
#include <cwchar>

extern "C" int cd_tray_add(HWND hwnd) {
    NOTIFYICONDATAW data{};
    data.cbSize = sizeof(data);
    data.hWnd = hwnd;
    data.uID = 1;
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = WM_APP + 88;
    data.hIcon = LoadIconW(GetModuleHandleW(nullptr), MAKEINTRESOURCEW(1));
    if (!data.hIcon) data.hIcon = LoadIconW(nullptr, IDI_APPLICATION);
    wcscpy_s(data.szTip, sizeof(data.szTip) / sizeof(data.szTip[0]), L"DesktopUI recovery");
    return Shell_NotifyIconW(NIM_ADD, &data) ? 1 : 0;
}
extern "C" void cd_tray_remove(HWND hwnd) {
    NOTIFYICONDATAW data{};
    data.cbSize = sizeof(data);
    data.hWnd = hwnd;
    data.uID = 1;
    Shell_NotifyIconW(NIM_DELETE, &data);
}