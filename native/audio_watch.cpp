// Read-only Core Audio notifications. The Rust callback just queues a bounded
// refresh; it never calls a device API or blocks from the COM callback.
#include <windows.h>
#include <mmdeviceapi.h>
#include <endpointvolume.h>
#include <atomic>
#include <new>
#include <cwchar>

using Wake = void (__cdecl *)(int);
class AudioEvents final : public IAudioEndpointVolumeCallback, public IMMNotificationClient {
    std::atomic<ULONG> refs{1};
    Wake wake;
public:
    explicit AudioEvents(Wake f) : wake(f) {}
    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID id, void** result) override {
        if (!result) return E_POINTER;
        *result = nullptr;
        if (id == __uuidof(IUnknown) || id == __uuidof(IAudioEndpointVolumeCallback))
            *result = static_cast<IAudioEndpointVolumeCallback*>(this);
        else if (id == __uuidof(IMMNotificationClient))
            *result = static_cast<IMMNotificationClient*>(this);
        else return E_NOINTERFACE;
        AddRef(); return S_OK;
    }
    ULONG STDMETHODCALLTYPE AddRef() override { return ++refs; }
    ULONG STDMETHODCALLTYPE Release() override {
        ULONG n = --refs;
        if (!n) delete this;
        return n;
    }
    HRESULT STDMETHODCALLTYPE OnNotify(PAUDIO_VOLUME_NOTIFICATION_DATA) override { wake(0); return S_OK; }
    HRESULT STDMETHODCALLTYPE OnDeviceStateChanged(LPCWSTR, DWORD) override { wake(1); return S_OK; }
    HRESULT STDMETHODCALLTYPE OnDeviceAdded(LPCWSTR) override { wake(1); return S_OK; }
    HRESULT STDMETHODCALLTYPE OnDeviceRemoved(LPCWSTR) override { wake(1); return S_OK; }
    HRESULT STDMETHODCALLTYPE OnDefaultDeviceChanged(EDataFlow flow, ERole, LPCWSTR) override {
        if (flow == eRender) wake(1);
        return S_OK;
    }
    HRESULT STDMETHODCALLTYPE OnPropertyValueChanged(LPCWSTR, const PROPERTYKEY) override { wake(1); return S_OK; }
};
struct AudioWatcher {
    IMMDeviceEnumerator* enumerator = nullptr;
    IAudioEndpointVolume* volume = nullptr;
    AudioEvents* events = nullptr;
    LPWSTR device_id = nullptr;
    bool registered = false;
    void disconnect_volume() {
        if (volume) {
            volume->UnregisterControlChangeNotify(events);
            volume->Release();
            volume = nullptr;
        }
        CoTaskMemFree(device_id); device_id = nullptr;
    }
    bool refresh() {
        if (!enumerator) return false;
        IMMDevice* device = nullptr;
        HRESULT hr = enumerator->GetDefaultAudioEndpoint(eRender, eConsole, &device);
        if (FAILED(hr)) hr = enumerator->GetDefaultAudioEndpoint(eRender, eMultimedia, &device);
        if (FAILED(hr) || !device) { disconnect_volume(); return false; }
        LPWSTR id = nullptr;
        hr = device->GetId(&id);
        if (FAILED(hr) || !id) { device->Release(); return false; }
        if (volume && device_id && std::wcscmp(id, device_id) == 0) {
            CoTaskMemFree(id); device->Release(); return true;
        }
        disconnect_volume();
        hr = device->Activate(__uuidof(IAudioEndpointVolume), CLSCTX_ALL, nullptr, reinterpret_cast<void**>(&volume));
        device->Release();
        if (FAILED(hr) || !volume) { CoTaskMemFree(id); return false; }
        if (FAILED(volume->RegisterControlChangeNotify(events))) {
            volume->Release(); volume = nullptr; CoTaskMemFree(id); return false;
        }
        device_id = id;
        return true;
    }
    ~AudioWatcher() {
        disconnect_volume();
        if (registered) enumerator->UnregisterEndpointNotificationCallback(events);
        if (enumerator) enumerator->Release();
        if (events) events->Release();
    }
};
extern "C" void* cd_audio_watch_start(Wake wake) {
    if (!wake) return nullptr;
    auto* watcher = new (std::nothrow) AudioWatcher;
    if (!watcher) return nullptr;
    watcher->events = new (std::nothrow) AudioEvents(wake);
    if (!watcher->events || FAILED(CoCreateInstance(__uuidof(MMDeviceEnumerator), nullptr, CLSCTX_ALL,
            __uuidof(IMMDeviceEnumerator), reinterpret_cast<void**>(&watcher->enumerator)))) {
        delete watcher; return nullptr;
    }
    watcher->registered = SUCCEEDED(watcher->enumerator->RegisterEndpointNotificationCallback(watcher->events));
    watcher->refresh();
    return watcher;
}
extern "C" int cd_audio_watch_refresh(void* ptr) {
    auto* watcher = static_cast<AudioWatcher*>(ptr);
    return watcher && watcher->refresh() && watcher->registered ? 1 : 0;
}
extern "C" void cd_audio_watch_stop(void* ptr) { delete static_cast<AudioWatcher*>(ptr); }
