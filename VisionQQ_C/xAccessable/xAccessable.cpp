#define NOMINMAX
#define XACCESSABLE_BUILD_DLL
#include "xAccessable.h"

#include <uiautomation.h>
#include <wrl/client.h>

#include <utf8.h>

#include <algorithm>
#include <climits>
#include <cstddef>
#include <cstdint>
#include <cwchar>
#include <cwctype>
#include <iomanip>
#include <iterator>
#include <mutex>
#include <sstream>
#include <string>
#include <utility>
#include <vector>

#pragma comment(lib, "Uiautomationcore.lib")
#pragma comment(lib, "Advapi32.lib")
#pragma comment(lib, "Ole32.lib")

static_assert(sizeof(XACCESSABLE_CHAT_ITEM) ==
    sizeof(wchar_t) * XACCESSABLE_CHAT_NAME_MAX + sizeof(int) * 6,
    "XACCESSABLE_CHAT_ITEM must not contain hidden padding");

namespace {

using Microsoft::WRL::ComPtr;

// A complete traversal should not hit these limits in normal QQ windows.
// They only keep a broken UI Automation provider from running forever.
constexpr size_t kMaxNodes = 200000;
constexpr int kMaxDepth = 4096;
constexpr int kMaxIndentDepth = 256;
constexpr size_t kMaxChildErrorsShown = 10;

std::string ToUtf8(const std::wstring& text) {
    std::vector<char> buffer;
    buffer.reserve(text.size() * 3);
    utf8::utf16to8(text.c_str(), text.c_str() + text.size(), std::back_inserter(buffer));
    return std::string(buffer.begin(), buffer.end());
}

void WriteToHandle(HANDLE handle, const std::wstring& text) {
    if (handle == nullptr || handle == INVALID_HANDLE_VALUE || text.empty()) return;

    DWORD mode = 0;
    if (GetConsoleMode(handle, &mode)) {
        const wchar_t* cursor = text.data();
        size_t remaining = text.size();
        while (remaining > 0) {
            const DWORD chunk = static_cast<DWORD>(std::min<size_t>(remaining, 16384));
            DWORD written = 0;
            if (!WriteConsoleW(handle, cursor, chunk, &written, nullptr) || written == 0) break;
            cursor += written;
            remaining -= written;
        }
        return;
    }

    // Pipes and files receive UTF-8. This keeps Chinese and Japanese chat names
    // readable when the DLL is called from Python or another console host.
    const std::string bytes = ToUtf8(text);
    const char* cursor = bytes.data();
    size_t remaining = bytes.size();
    while (remaining > 0) {
        const DWORD chunk = static_cast<DWORD>(std::min<size_t>(remaining, 16384));
        DWORD written = 0;
        if (!WriteFile(handle, cursor, chunk, &written, nullptr) || written == 0) break;
        cursor += written;
        remaining -= written;
    }
}

void PrintLine(const std::wstring& text) {
    WriteToHandle(GetStdHandle(STD_OUTPUT_HANDLE), text + L"\n");
}

void PrintError(const std::wstring& text) {
    WriteToHandle(GetStdHandle(STD_ERROR_HANDLE), text + L"\n");
}

std::wstring FormatHr(HRESULT hr) {
    std::wostringstream out;
    out << L"0x" << std::uppercase << std::hex << std::setw(8) << std::setfill(L'0')
        << static_cast<unsigned long>(hr);
    return out.str();
}

std::wstring FormatPointer(const void* pointer) {
    std::wostringstream out;
    out << L"0x" << std::uppercase << std::hex << reinterpret_cast<uintptr_t>(pointer);
    return out.str();
}

std::wstring PadNumber(size_t number) {
    std::wstring text = std::to_wstring(number);
    if (text.size() < 6) text.insert(0, 6 - text.size(), L'0');
    return text;
}

std::wstring Escape(const std::wstring& text) {
    static constexpr wchar_t kHex[] = L"0123456789ABCDEF";
    std::wstring result;
    result.reserve(text.size());
    for (const wchar_t ch : text) {
        switch (ch) {
        case L'\\': result += L"\\\\"; break;
        case L'"': result += L"\\\""; break;
        case L'\r': result += L"\\r"; break;
        case L'\n': result += L"\\n"; break;
        case L'\t': result += L"\\t"; break;
        default:
            if (ch < 0x20 || ch == 0x7f) {
                result += L"\\u";
                result.push_back(kHex[(static_cast<unsigned int>(ch) >> 12) & 0xf]);
                result.push_back(kHex[(static_cast<unsigned int>(ch) >> 8) & 0xf]);
                result.push_back(kHex[(static_cast<unsigned int>(ch) >> 4) & 0xf]);
                result.push_back(kHex[static_cast<unsigned int>(ch) & 0xf]);
            } else {
                result.push_back(ch);
            }
            break;
        }
    }
    return result;
}

// QQ's Chromium accessibility provider does not expose its tree to a
// Low-integrity client: only the native window wrapper is returned.
std::wstring CurrentIntegrityLabel() {
    HANDLE token = nullptr;
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token)) return L"unknown";

    DWORD needed = 0;
    GetTokenInformation(token, TokenIntegrityLevel, nullptr, 0, &needed);
    if (GetLastError() != ERROR_INSUFFICIENT_BUFFER || needed == 0) {
        CloseHandle(token);
        return L"unknown";
    }

    std::vector<BYTE> buffer(needed);
    if (!GetTokenInformation(token, TokenIntegrityLevel, buffer.data(), needed, &needed)) {
        CloseHandle(token);
        return L"unknown";
    }
    CloseHandle(token);

    const auto* label = reinterpret_cast<const TOKEN_MANDATORY_LABEL*>(buffer.data());
    PUCHAR count = GetSidSubAuthorityCount(label->Label.Sid);
    if (count == nullptr || *count == 0) return L"unknown";
    const DWORD rid = *GetSidSubAuthority(label->Label.Sid, static_cast<DWORD>(*count - 1));
    switch (rid) {
    case 0x0000: return L"Untrusted";
    case 0x1000: return L"Low";
    case 0x2000: return L"Medium";
    case 0x2100: return L"MediumPlus";
    case 0x3000: return L"High";
    case 0x4000: return L"System";
    case 0x5000: return L"ProtectedProcess";
    default: return L"0x" + std::to_wstring(rid);
    }
}

std::wstring WindowTitle(HWND hwnd) {
    wchar_t buffer[512]{};
    GetWindowTextW(hwnd, buffer, static_cast<int>(std::size(buffer)));
    return buffer;
}

std::wstring WindowClass(HWND hwnd) {
    wchar_t buffer[256]{};
    GetClassNameW(hwnd, buffer, static_cast<int>(std::size(buffer)));
    return buffer;
}

bool IsWindowReady(HWND hwnd) {
    if (!IsWindow(hwnd) || !IsWindowVisible(hwnd) || IsIconic(hwnd)) return false;
    RECT rect{};
    if (!GetWindowRect(hwnd, &rect)) return false;
    return rect.right - rect.left >= 300 && rect.bottom - rect.top >= 300 &&
        rect.top > -30000 && rect.left > -30000;
}

struct WindowSearch {
    HWND firstQQ = nullptr;
    HWND firstReadyQQ = nullptr;
};

BOOL CALLBACK EnumQQWindows(HWND hwnd, LPARAM lParam) {
    auto& search = *reinterpret_cast<WindowSearch*>(lParam);
    const std::wstring title = WindowTitle(hwnd);
    if (title != L"QQ") return TRUE;

    const std::wstring className = WindowClass(hwnd);
    if (className != L"Chrome_WidgetWin_1" && className != L"TXGuiFoundation") return TRUE;

    if (search.firstQQ == nullptr) search.firstQQ = hwnd;
    if (search.firstReadyQQ == nullptr && IsWindowReady(hwnd)) {
        search.firstReadyQQ = hwnd;
        return FALSE;
    }
    return TRUE;
}

struct WindowInfo {
    HWND hwnd = nullptr;
    DWORD processId = 0;
    std::wstring title;
    std::wstring className;
    bool ready = false;
};

WindowInfo FindQQWindow() {
    WindowSearch search;
    EnumWindows(EnumQQWindows, reinterpret_cast<LPARAM>(&search));

    WindowInfo info;
    info.hwnd = search.firstReadyQQ != nullptr ? search.firstReadyQQ : search.firstQQ;
    info.ready = search.firstReadyQQ != nullptr;
    if (info.hwnd != nullptr) {
        GetWindowThreadProcessId(info.hwnd, &info.processId);
        info.title = WindowTitle(info.hwnd);
        info.className = WindowClass(info.hwnd);
    }
    return info;
}

std::wstring ControlTypeName(CONTROLTYPEID type) {
    switch (type) {
    case UIA_ButtonControlTypeId: return L"Button";
    case UIA_CalendarControlTypeId: return L"Calendar";
    case UIA_CheckBoxControlTypeId: return L"CheckBox";
    case UIA_ComboBoxControlTypeId: return L"ComboBox";
    case UIA_EditControlTypeId: return L"Edit";
    case UIA_HyperlinkControlTypeId: return L"Hyperlink";
    case UIA_ImageControlTypeId: return L"Image";
    case UIA_ListItemControlTypeId: return L"ListItem";
    case UIA_ListControlTypeId: return L"List";
    case UIA_MenuControlTypeId: return L"Menu";
    case UIA_MenuBarControlTypeId: return L"MenuBar";
    case UIA_MenuItemControlTypeId: return L"MenuItem";
    case UIA_ProgressBarControlTypeId: return L"ProgressBar";
    case UIA_RadioButtonControlTypeId: return L"RadioButton";
    case UIA_ScrollBarControlTypeId: return L"ScrollBar";
    case UIA_SliderControlTypeId: return L"Slider";
    case UIA_SpinnerControlTypeId: return L"Spinner";
    case UIA_StatusBarControlTypeId: return L"StatusBar";
    case UIA_TabControlTypeId: return L"Tab";
    case UIA_TabItemControlTypeId: return L"TabItem";
    case UIA_TextControlTypeId: return L"Text";
    case UIA_ToolBarControlTypeId: return L"ToolBar";
    case UIA_ToolTipControlTypeId: return L"ToolTip";
    case UIA_TreeControlTypeId: return L"Tree";
    case UIA_TreeItemControlTypeId: return L"TreeItem";
    case UIA_CustomControlTypeId: return L"Custom";
    case UIA_GroupControlTypeId: return L"Group";
    case UIA_ThumbControlTypeId: return L"Thumb";
    case UIA_DataGridControlTypeId: return L"DataGrid";
    case UIA_DataItemControlTypeId: return L"DataItem";
    case UIA_DocumentControlTypeId: return L"Document";
    case UIA_SplitButtonControlTypeId: return L"SplitButton";
    case UIA_WindowControlTypeId: return L"Window";
    case UIA_PaneControlTypeId: return L"Pane";
    case UIA_HeaderControlTypeId: return L"Header";
    case UIA_HeaderItemControlTypeId: return L"HeaderItem";
    case UIA_TableControlTypeId: return L"Table";
    case UIA_TitleBarControlTypeId: return L"TitleBar";
    case UIA_SeparatorControlTypeId: return L"Separator";
    case UIA_SemanticZoomControlTypeId: return L"SemanticZoom";
    case UIA_AppBarControlTypeId: return L"AppBar";
    default: return L"ControlType(" + std::to_wstring(type) + L")";
    }
}

template <typename Getter>
std::wstring ReadBstr(IUIAutomationElement* element, Getter getter) {
    BSTR value = nullptr;
    const HRESULT hr = (element->*getter)(&value);
    if (FAILED(hr) || value == nullptr) {
        if (value != nullptr) SysFreeString(value);
        return {};
    }
    std::wstring text(value, SysStringLen(value));
    SysFreeString(value);
    return text;
}

bool HasClassToken(const std::wstring& className, const wchar_t* token) {
    const size_t tokenLength = std::wcslen(token);
    size_t position = 0;
    while ((position = className.find(token, position)) != std::wstring::npos) {
        const bool leftBoundary = position == 0 || std::iswspace(className[position - 1]) != 0;
        const bool rightBoundary = position + tokenLength == className.size() ||
            std::iswspace(className[position + tokenLength]) != 0;
        if (leftBoundary && rightBoundary) return true;
        position += tokenLength;
    }
    return false;
}

std::wstring BoolField(HRESULT hr, BOOL value) {
    if (FAILED(hr)) return L"?";
    return value ? L"1" : L"0";
}

using DpiAwarenessPrologueFn = bool(__cdecl*)();

// InputEvent.dll already exports the process-level DPI initializer used by
// other VisionQQ_C modules. Load the copy next to this DLL when present; this
// is a best-effort prologue and callers that already set DPI awareness keep
// their own mode.
void CallInputEventDpiPrologueOnce() {
    static std::once_flag once;
    std::call_once(once, [] {
        HMODULE selfModule = nullptr;
        if (!GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS |
                    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                reinterpret_cast<LPCWSTR>(&CallInputEventDpiPrologueOnce),
                &selfModule)) {
            return;
        }

        wchar_t modulePath[MAX_PATH]{};
        const DWORD length = GetModuleFileNameW(
            selfModule, modulePath, static_cast<DWORD>(std::size(modulePath)));
        if (length == 0 || length >= static_cast<DWORD>(std::size(modulePath))) return;

        std::wstring inputEventPath(modulePath, length);
        const size_t slash = inputEventPath.find_last_of(L"\\/");
        if (slash == std::wstring::npos) return;
        inputEventPath.resize(slash + 1);
        inputEventPath += L"InputEvent.dll";

        HMODULE inputEvent = LoadLibraryW(inputEventPath.c_str());
        if (inputEvent == nullptr) return;
        const auto prologue = reinterpret_cast<DpiAwarenessPrologueFn>(
            GetProcAddress(inputEvent, "DPIAwarenessPrologue"));
        if (prologue != nullptr) prologue();
    });
}

class InputEventDpiInitializer {
public:
    InputEventDpiInitializer() { CallInputEventDpiPrologueOnce(); }
};

// Per-monitor awareness is needed for physical screen rectangles. It is set
// only for the calling thread, after the InputEvent process-level prologue, so
// loading this DLL does not force a DPI policy on the host's other threads.
class ThreadDpiAwarenessGuard {
public:
    ThreadDpiAwarenessGuard() {
        previous_ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    ~ThreadDpiAwarenessGuard() {
        if (previous_ != nullptr) SetThreadDpiAwarenessContext(previous_);
    }
    ThreadDpiAwarenessGuard(const ThreadDpiAwarenessGuard&) = delete;
    ThreadDpiAwarenessGuard& operator=(const ThreadDpiAwarenessGuard&) = delete;

private:
    DPI_AWARENESS_CONTEXT previous_ = nullptr;
};

// A DLL may already be loaded into a COM-initialized host. RPC_E_CHANGED_MODE
// means COM is usable in another apartment and must not be uninitialized here.
class ComInitGuard {
public:
    ComInitGuard() : result_(CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED)) {}
    ~ComInitGuard() {
        if (SUCCEEDED(result_)) CoUninitialize();
    }
    ComInitGuard(const ComInitGuard&) = delete;
    ComInitGuard& operator=(const ComInitGuard&) = delete;

    bool usable() const { return SUCCEEDED(result_) || result_ == RPC_E_CHANGED_MODE; }
    HRESULT result() const { return result_; }

private:
    HRESULT result_;
};

struct TraversalStats {
    size_t nodes = 0;
    int maxDepth = 0;
    size_t childErrors = 0;
    bool nodeLimitReached = false;
    bool depthLimitReached = false;
};

struct PendingNode {
    ComPtr<IUIAutomationElement> element;
    int depth = 0;
};

struct AutomationContext {
    InputEventDpiInitializer inputEventDpi;
    ThreadDpiAwarenessGuard dpi;
    ComInitGuard com;
    ComPtr<IUIAutomation> automation;
    ComPtr<IUIAutomationTreeWalker> walker;
    ComPtr<IUIAutomationElement> root;
    WindowInfo window;
    std::wstring integrity;
    bool lowIntegrity = false;
    int error = XACCESSABLE_OK;
    std::wstring errorDetail;

    bool Fail(int code, std::wstring detail) {
        error = code;
        errorDetail = std::move(detail);
        return false;
    }

    bool Open(bool requireReady);
};

bool AutomationContext::Open(bool requireReady) {
    window = FindQQWindow();
    if (window.hwnd == nullptr) {
        return Fail(XACCESSABLE_ERR_NO_QQ_WINDOW,
            L"QQ window not found (expected class Chrome_WidgetWin_1 and title QQ)");
    }

    integrity = CurrentIntegrityLabel();
    lowIntegrity = integrity == L"Low" || integrity == L"Untrusted";
    if (lowIntegrity) {
        return Fail(XACCESSABLE_ERR_LOW_INTEGRITY,
            L"process is Low integrity; QQ's Chromium tree cannot be read");
    }
    if (requireReady && !window.ready) {
        return Fail(XACCESSABLE_ERR_QQ_NOT_READY,
            L"QQ window is hidden, minimized, or too small");
    }
    if (!com.usable()) {
        return Fail(XACCESSABLE_ERR_UIA, L"CoInitializeEx failed: " + FormatHr(com.result()));
    }

    HRESULT hr = CoCreateInstance(
        CLSID_CUIAutomation, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(automation.GetAddressOf()));
    if (FAILED(hr) || !automation) {
        return Fail(XACCESSABLE_ERR_UIA, L"Could not create IUIAutomation: " + FormatHr(hr));
    }

    hr = automation->get_RawViewWalker(walker.GetAddressOf());
    if (FAILED(hr) || !walker) {
        return Fail(XACCESSABLE_ERR_UIA, L"Could not create the RawViewWalker: " + FormatHr(hr));
    }

    hr = automation->ElementFromHandle(window.hwnd, root.GetAddressOf());
    if (FAILED(hr) || !root) {
        return Fail(XACCESSABLE_ERR_UIA, L"ElementFromHandle failed: " + FormatHr(hr));
    }
    return true;
}

bool ReadChildren(
    IUIAutomationTreeWalker* walker,
    IUIAutomationElement* element,
    size_t number,
    std::vector<ComPtr<IUIAutomationElement>>& children,
    TraversalStats& stats,
    bool reportErrors) {
    children.clear();
    ComPtr<IUIAutomationElement> child;
    HRESULT hr = walker->GetFirstChildElement(element, child.GetAddressOf());
    while (SUCCEEDED(hr) && child) {
        children.push_back(std::move(child));
        ComPtr<IUIAutomationElement> next;
        hr = walker->GetNextSiblingElement(children.back().Get(), next.GetAddressOf());
        child = std::move(next);
    }
    if (FAILED(hr)) {
        ++stats.childErrors;
        if (reportErrors && stats.childErrors <= kMaxChildErrorsShown) {
            PrintError(L"[warn] node " + PadNumber(number) + L": child traversal failed: " +
                FormatHr(hr));
        }
        return false;
    }
    return true;
}

bool CheckDepthLimit(
    IUIAutomationTreeWalker* walker,
    IUIAutomationElement* element,
    int depth,
    size_t number,
    TraversalStats& stats,
    bool reportErrors) {
    if (depth < kMaxDepth) return false;

    ComPtr<IUIAutomationElement> child;
    const HRESULT hr = walker->GetFirstChildElement(element, child.GetAddressOf());
    if (SUCCEEDED(hr) && child) {
        stats.depthLimitReached = true;
    } else if (FAILED(hr)) {
        ++stats.childErrors;
        if (reportErrors && stats.childErrors <= kMaxChildErrorsShown) {
            PrintError(L"[warn] node " + PadNumber(number) + L": GetFirstChildElement failed: " +
                FormatHr(hr));
        }
    }
    return true;
}

std::wstring NodeLine(IUIAutomationElement* element, int depth, size_t number) {
    CONTROLTYPEID controlType = 0;
    const HRESULT hrType = element->get_CurrentControlType(&controlType);
    const std::wstring name = ReadBstr(element, &IUIAutomationElement::get_CurrentName);
    const std::wstring automationId = ReadBstr(element, &IUIAutomationElement::get_CurrentAutomationId);
    const std::wstring className = ReadBstr(element, &IUIAutomationElement::get_CurrentClassName);

    RECT rect{};
    const HRESULT hrRect = element->get_CurrentBoundingRectangle(&rect);
    BOOL enabled = FALSE;
    BOOL offscreen = FALSE;
    BOOL keyboardFocusable = FALSE;
    BOOL controlElement = FALSE;
    BOOL contentElement = FALSE;
    const HRESULT hrEnabled = element->get_CurrentIsEnabled(&enabled);
    const HRESULT hrOffscreen = element->get_CurrentIsOffscreen(&offscreen);
    const HRESULT hrFocusable = element->get_CurrentIsKeyboardFocusable(&keyboardFocusable);
    const HRESULT hrControl = element->get_CurrentIsControlElement(&controlElement);
    const HRESULT hrContent = element->get_CurrentIsContentElement(&contentElement);

    std::wstring line;
    line.append(static_cast<size_t>(std::min(depth, kMaxIndentDepth)) * 2, L' ');
    line += L"[";
    line += PadNumber(number);
    line += L"] d=";
    line += std::to_wstring(depth);
    line += L" ";
    line += SUCCEEDED(hrType) ? ControlTypeName(controlType) : L"<ControlType " + FormatHr(hrType) + L">";
    line += L" name=\"";
    line += Escape(name);
    line += L"\" automationId=\"";
    line += Escape(automationId);
    line += L"\" className=\"";
    line += Escape(className);
    line += L"\"";
    if (SUCCEEDED(hrRect)) {
        line += L" rect=";
        line += std::to_wstring(rect.left) + L"," + std::to_wstring(rect.top) + L"," +
            std::to_wstring(rect.right - rect.left) + L"," + std::to_wstring(rect.bottom - rect.top);
    } else {
        line += L" rect=?";
    }
    line += L" enabled=" + BoolField(hrEnabled, enabled);
    line += L" offscreen=" + BoolField(hrOffscreen, offscreen);
    line += L" keyboardFocusable=" + BoolField(hrFocusable, keyboardFocusable);
    line += L" control=" + BoolField(hrControl, controlElement);
    line += L" content=" + BoolField(hrContent, contentElement);
    return line;
}

void PrintTree(IUIAutomationTreeWalker* walker, IUIAutomationElement* root, TraversalStats& stats) {
    std::vector<PendingNode> stack;
    stack.push_back({ComPtr<IUIAutomationElement>(root), 0});
    std::vector<ComPtr<IUIAutomationElement>> children;

    while (!stack.empty()) {
        if (stats.nodes >= kMaxNodes) {
            stats.nodeLimitReached = true;
            break;
        }

        PendingNode pending = std::move(stack.back());
        stack.pop_back();
        IUIAutomationElement* element = pending.element.Get();
        const size_t number = ++stats.nodes;
        stats.maxDepth = std::max(stats.maxDepth, pending.depth);
        PrintLine(NodeLine(element, pending.depth, number));

        if (CheckDepthLimit(walker, element, pending.depth, number, stats, true)) continue;

        ReadChildren(walker, element, number, children, stats, true);
        for (auto it = children.rbegin(); it != children.rend(); ++it) {
            stack.push_back({std::move(*it), pending.depth + 1});
        }
    }
}

ComPtr<IUIAutomationElement> FindFirstByClassToken(
    IUIAutomationTreeWalker* walker,
    IUIAutomationElement* root,
    const wchar_t* token,
    TraversalStats& stats) {
    std::vector<PendingNode> stack;
    stack.push_back({ComPtr<IUIAutomationElement>(root), 0});
    std::vector<ComPtr<IUIAutomationElement>> children;

    while (!stack.empty()) {
        if (stats.nodes >= kMaxNodes) {
            stats.nodeLimitReached = true;
            break;
        }

        PendingNode pending = std::move(stack.back());
        stack.pop_back();
        const size_t number = ++stats.nodes;
        stats.maxDepth = std::max(stats.maxDepth, pending.depth);

        const std::wstring className = ReadBstr(
            pending.element.Get(), &IUIAutomationElement::get_CurrentClassName);
        if (HasClassToken(className, token)) return pending.element;

        if (CheckDepthLimit(walker, pending.element.Get(), pending.depth, number, stats, false)) continue;

        ReadChildren(walker, pending.element.Get(), number, children, stats, false);
        for (auto it = children.rbegin(); it != children.rend(); ++it) {
            stack.push_back({std::move(*it), pending.depth + 1});
        }
    }
    return {};
}

void CollectByClassToken(
    IUIAutomationTreeWalker* walker,
    IUIAutomationElement* root,
    const wchar_t* token,
    std::vector<ComPtr<IUIAutomationElement>>& found,
    TraversalStats& stats) {
    std::vector<PendingNode> stack;
    stack.push_back({ComPtr<IUIAutomationElement>(root), 0});
    std::vector<ComPtr<IUIAutomationElement>> children;

    while (!stack.empty()) {
        if (stats.nodes >= kMaxNodes) {
            stats.nodeLimitReached = true;
            break;
        }

        PendingNode pending = std::move(stack.back());
        stack.pop_back();
        const size_t number = ++stats.nodes;
        stats.maxDepth = std::max(stats.maxDepth, pending.depth);

        const std::wstring className = ReadBstr(
            pending.element.Get(), &IUIAutomationElement::get_CurrentClassName);
        if (HasClassToken(className, token)) found.push_back(pending.element);

        if (CheckDepthLimit(walker, pending.element.Get(), pending.depth, number, stats, false)) continue;

        ReadChildren(walker, pending.element.Get(), number, children, stats, false);
        for (auto it = children.rbegin(); it != children.rend(); ++it) {
            stack.push_back({std::move(*it), pending.depth + 1});
        }
    }
}

bool HasTraversalProblem(const TraversalStats& stats) {
    return stats.childErrors > 0 || stats.nodeLimitReached || stats.depthLimitReached;
}

std::wstring ReadChatTitle(
    IUIAutomationTreeWalker* walker,
    IUIAutomationElement* item,
    bool& failed) {
    failed = false;

    TraversalStats infoStats;
    ComPtr<IUIAutomationElement> info = FindFirstByClassToken(walker, item, L"item__info", infoStats);
    if (!info) {
        failed = true;
        return {};
    }

    std::vector<ComPtr<IUIAutomationElement>> infoChildren;
    TraversalStats childStats;
    if (!ReadChildren(walker, info.Get(), 0, infoChildren, childStats, false) ||
        HasTraversalProblem(childStats)) {
        failed = true;
        return {};
    }

    // item__info begins with the title Text node. Later children are the
    // timestamp, message preview, unread badge, or optional icons.
    for (const auto& child : infoChildren) {
        CONTROLTYPEID type = 0;
        if (FAILED(child->get_CurrentControlType(&type)) || type != UIA_TextControlTypeId) continue;
        std::wstring name = ReadBstr(child.Get(), &IUIAutomationElement::get_CurrentName);
        if (!name.empty()) return name;
    }

    failed = true;
    return {};
}

std::wstring FindFirstNonEmptyText(
    IUIAutomationTreeWalker* walker,
    IUIAutomationElement* root,
    TraversalStats& stats) {
    std::vector<PendingNode> stack;
    stack.push_back({ComPtr<IUIAutomationElement>(root), 0});
    std::vector<ComPtr<IUIAutomationElement>> children;

    while (!stack.empty()) {
        if (stats.nodes >= kMaxNodes) {
            stats.nodeLimitReached = true;
            break;
        }

        PendingNode pending = std::move(stack.back());
        stack.pop_back();
        const size_t number = ++stats.nodes;
        stats.maxDepth = std::max(stats.maxDepth, pending.depth);

        CONTROLTYPEID type = 0;
        if (SUCCEEDED(pending.element->get_CurrentControlType(&type)) &&
            type == UIA_TextControlTypeId) {
            std::wstring name = ReadBstr(
                pending.element.Get(), &IUIAutomationElement::get_CurrentName);
            if (!name.empty()) return name;
        }

        if (CheckDepthLimit(walker, pending.element.Get(), pending.depth, number, stats, false)) continue;

        ReadChildren(walker, pending.element.Get(), number, children, stats, false);
        for (auto it = children.rbegin(); it != children.rend(); ++it) {
            stack.push_back({std::move(*it), pending.depth + 1});
        }
    }
    return {};
}

int ParseUnreadDisplayValue(const std::wstring& text) {
    size_t position = 0;
    while (position < text.size() && std::iswspace(text[position]) != 0) ++position;
    if (position >= text.size() || std::iswdigit(text[position]) == 0) return -1;

    // QQ can render a capped badge such as "99+". The numeric prefix is the
    // only count exposed by the accessibility tree in that case.
    long long value = 0;
    while (position < text.size() && std::iswdigit(text[position]) != 0) {
        value = value * 10 + (text[position] - L'0');
        if (value > INT_MAX) value = INT_MAX;
        ++position;
    }
    return static_cast<int>(value);
}

int ReadUnreadCount(
    IUIAutomationTreeWalker* walker,
    IUIAutomationElement* item,
    bool& failed) {
    failed = false;

    // The outer announcement "1条未读" is not the real value. The real value
    // is the Text inside the q-badge-num element, e.g. 1条未读 -> Text "7".
    TraversalStats badgeStats;
    ComPtr<IUIAutomationElement> badge = FindFirstByClassToken(
        walker, item, L"q-badge-num", badgeStats);
    if (badge) {
        TraversalStats textStats;
        const std::wstring text = FindFirstNonEmptyText(walker, badge.Get(), textStats);
        if (HasTraversalProblem(textStats)) {
            failed = true;
            return 0;
        }
        return text.empty() ? -1 : ParseUnreadDisplayValue(text);
    }
    if (HasTraversalProblem(badgeStats)) {
        failed = true;
        return 0;
    }

    // A muted conversation can show a dot instead of a number.
    TraversalStats dotStats;
    ComPtr<IUIAutomationElement> dot = FindFirstByClassToken(
        walker, item, L"q-badge-dot", dotStats);
    if (HasTraversalProblem(dotStats)) {
        failed = true;
        return 0;
    }
    return dot ? -1 : 0;
}

struct ChatData {
    std::wstring name;
    int x = 0;
    int y = 0;
    int width = 0;
    int height = 0;
    int offscreen = 0;
    int unreadCount = 0;
};

int CollectQQChats(AutomationContext& ctx, std::vector<ChatData>& chats) {
    TraversalStats listStats;
    ComPtr<IUIAutomationElement> list = FindFirstByClassToken(
        ctx.walker.Get(), ctx.root.Get(), L"recent-contact-list", listStats);
    if (!list) {
        return HasTraversalProblem(listStats) ? XACCESSABLE_ERR_INCOMPLETE : 0;
    }

    std::vector<ComPtr<IUIAutomationElement>> items;
    TraversalStats itemStats;
    CollectByClassToken(ctx.walker.Get(), list.Get(), L"recent-contact-item", items, itemStats);
    if (HasTraversalProblem(itemStats)) return XACCESSABLE_ERR_INCOMPLETE;

    chats.reserve(items.size());
    for (const auto& item : items) {
        bool titleFailed = false;
        const std::wstring title = ReadChatTitle(ctx.walker.Get(), item.Get(), titleFailed);
        if (titleFailed || title.empty()) return XACCESSABLE_ERR_INCOMPLETE;

        bool unreadFailed = false;
        const int unreadCount = ReadUnreadCount(ctx.walker.Get(), item.Get(), unreadFailed);
        if (unreadFailed) return XACCESSABLE_ERR_INCOMPLETE;

        RECT rect{};
        if (FAILED(item->get_CurrentBoundingRectangle(&rect))) return XACCESSABLE_ERR_INCOMPLETE;
        BOOL offscreen = FALSE;
        if (FAILED(item->get_CurrentIsOffscreen(&offscreen))) return XACCESSABLE_ERR_INCOMPLETE;

        ChatData chat;
        chat.name = title;
        chat.x = rect.left;
        chat.y = rect.top;
        chat.width = rect.right - rect.left;
        chat.height = rect.bottom - rect.top;
        chat.offscreen = offscreen ? 1 : 0;
        chat.unreadCount = unreadCount;
        chats.push_back(std::move(chat));
    }
    return XACCESSABLE_OK;
}

void FillChatItem(XACCESSABLE_CHAT_ITEM& target, const ChatData& source) {
    ZeroMemory(&target, sizeof(target));
    const size_t copyCount = std::min(
        source.name.size(), static_cast<size_t>(XACCESSABLE_CHAT_NAME_MAX - 1));
    std::wmemcpy(target.name, source.name.data(), copyCount);
    target.name[copyCount] = L'\0';
    target.x = source.x;
    target.y = source.y;
    target.width = source.width;
    target.height = source.height;
    target.offscreen = source.offscreen;
    target.unread_count = source.unreadCount;
}

int QueryChats(std::vector<ChatData>& chats) {
    AutomationContext ctx;
    if (!ctx.Open(true)) return ctx.error;
    return CollectQQChats(ctx, chats);
}

int ReadSelfName(
    IUIAutomationTreeWalker* walker,
    IUIAutomationElement* root,
    std::wstring& selfName) {
    TraversalStats cardStats;
    ComPtr<IUIAutomationElement> card = FindFirstByClassToken(
        walker, root, L"topbar-profile", cardStats);
    if (HasTraversalProblem(cardStats)) return XACCESSABLE_ERR_INCOMPLETE;

    ComPtr<IUIAutomationElement> nicknameContainer;
    TraversalStats nicknameStats;
    if (card) {
        nicknameContainer = FindFirstByClassToken(
            walker, card.Get(), L"profile-nickname__text", nicknameStats);
    } else {
        // Fallback for a layout where the outer card class changes.
        nicknameContainer = FindFirstByClassToken(
            walker, root, L"profile-nickname__text", nicknameStats);
    }
    if (HasTraversalProblem(nicknameStats)) return XACCESSABLE_ERR_INCOMPLETE;
    if (!nicknameContainer) return XACCESSABLE_ERR_SELF_NAME_NOT_FOUND;

    TraversalStats textStats;
    selfName = FindFirstNonEmptyText(walker, nicknameContainer.Get(), textStats);
    if (HasTraversalProblem(textStats)) return XACCESSABLE_ERR_INCOMPLETE;
    return selfName.empty() ? XACCESSABLE_ERR_SELF_NAME_NOT_FOUND : XACCESSABLE_OK;
}

}  // namespace

extern "C" XACCESSABLE_API int __cdecl ShowAccessibilityTree(void) {
    AutomationContext ctx;
    if (!ctx.Open(false)) {
        PrintError(L"[xAccessable] " + ctx.errorDetail);
        return ctx.error;
    }

    PrintLine(L"QQ accessibility tree (UI Automation, RawViewWalker)");
    PrintLine(L"window: hwnd=" + FormatPointer(ctx.window.hwnd) +
        L" pid=" + std::to_wstring(ctx.window.processId) +
        L" class=\"" + Escape(ctx.window.className) +
        L"\" title=\"" + Escape(ctx.window.title) + L"\"");
    PrintLine(L"integrity: " + ctx.integrity);
    if (!ctx.window.ready) {
        PrintLine(L"warning: QQ window is hidden, minimized, or too small; the tree may be incomplete");
    }
    PrintLine(L"");

    TraversalStats stats;
    PrintTree(ctx.walker.Get(), ctx.root.Get(), stats);

    const bool complete = ctx.window.ready &&
        !stats.nodeLimitReached && !stats.depthLimitReached && stats.childErrors == 0;
    PrintLine(L"");
    PrintLine(L"summary: nodes=" + std::to_wstring(stats.nodes) +
        L" maxDepth=" + std::to_wstring(stats.maxDepth) +
        L" childReadErrors=" + std::to_wstring(stats.childErrors) +
        L" complete=" + (complete ? L"yes" : L"no"));
    if (!ctx.window.ready) {
        PrintError(L"[incomplete] QQ window is hidden, minimized, or too small.");
    }
    if (stats.childErrors > 0) {
        PrintError(L"[incomplete] Some UI Automation child nodes could not be read.");
    }
    if (stats.nodeLimitReached) {
        PrintError(L"[incomplete] Traversal stopped at the node limit (" +
            std::to_wstring(kMaxNodes) + L").");
    }
    if (stats.depthLimitReached) {
        PrintError(L"[incomplete] Traversal stopped at the depth limit (" +
            std::to_wstring(kMaxDepth) + L").");
    }

    if (!ctx.window.ready) return XACCESSABLE_ERR_QQ_NOT_READY;
    return complete ? XACCESSABLE_OK : XACCESSABLE_ERR_INCOMPLETE;
}

extern "C" XACCESSABLE_API int __cdecl GetQQChats(XACCESSABLE_CHAT_ITEM* items, int capacity) {
    if (capacity < 0 || (capacity > 0 && items == nullptr)) {
        return XACCESSABLE_ERR_INVALID_ARGUMENT;
    }

    std::vector<ChatData> chats;
    const int status = QueryChats(chats);
    if (status < 0) return status;

    if (items != nullptr && capacity > 0) {
        const size_t outputCount = std::min(static_cast<size_t>(capacity), chats.size());
        for (size_t i = 0; i < outputCount; ++i) {
            FillChatItem(items[i], chats[i]);
        }
    }
    return static_cast<int>(chats.size());
}

extern "C" XACCESSABLE_API int __cdecl GetQQChatCount(void) {
    return GetQQChats(nullptr, 0);
}

extern "C" XACCESSABLE_API int __cdecl GetQQChatByIndex(int index, XACCESSABLE_CHAT_ITEM* item) {
    if (index < 0 || item == nullptr) return XACCESSABLE_ERR_INVALID_ARGUMENT;

    std::vector<ChatData> chats;
    const int status = QueryChats(chats);
    if (status < 0) return status;
    if (static_cast<size_t>(index) >= chats.size()) return 0;

    FillChatItem(*item, chats[static_cast<size_t>(index)]);
    return 1;
}

extern "C" XACCESSABLE_API int __cdecl GetQQSelfName(wchar_t* name, int capacity) {
    if (capacity < 0) return XACCESSABLE_ERR_INVALID_ARGUMENT;

    AutomationContext ctx;
    if (!ctx.Open(true)) return ctx.error;

    std::wstring selfName;
    const int status = ReadSelfName(ctx.walker.Get(), ctx.root.Get(), selfName);
    if (status < 0) return status;

    if (name != nullptr && capacity > 0) {
        const size_t copyCount = std::min(
            selfName.size(), static_cast<size_t>(capacity - 1));
        if (copyCount > 0) std::wmemcpy(name, selfName.data(), copyCount);
        name[copyCount] = L'\0';
    }
    return static_cast<int>(selfName.size());
}
