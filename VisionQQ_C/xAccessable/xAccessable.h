#pragma once

#include <windows.h>

#if defined(XACCESSABLE_BUILD_DLL)
#define XACCESSABLE_API __declspec(dllexport)
#else
#define XACCESSABLE_API __declspec(dllimport)
#endif

#define XACCESSABLE_CHAT_NAME_MAX 512

typedef enum XACCESSABLE_RESULT {
    XACCESSABLE_OK = 0,
    XACCESSABLE_ERR_NO_QQ_WINDOW = -1,
    XACCESSABLE_ERR_LOW_INTEGRITY = -2,
    XACCESSABLE_ERR_QQ_NOT_READY = -3,
    XACCESSABLE_ERR_UIA = -4,
    XACCESSABLE_ERR_INCOMPLETE = -5,
    XACCESSABLE_ERR_INVALID_ARGUMENT = -6,
    XACCESSABLE_ERR_SELF_NAME_NOT_FOUND = -7,
} XACCESSABLE_RESULT;

#ifdef __cplusplus
extern "C" {
#endif

typedef struct XACCESSABLE_CHAT_ITEM {
    wchar_t name[XACCESSABLE_CHAT_NAME_MAX];
    int x;
    int y;
    int width;
    int height;
    int offscreen;  // 1 when the item is outside the visible part of the list
    // Displayed unread count from the innermost numeric badge text ("99+" -> 99).
    // 0 means no unread badge; -1 means an unread dot/non-numeric badge exists.
    int unread_count;
} XACCESSABLE_CHAT_ITEM;

// Print the complete QQ UI Automation Raw View tree to standard output.
// Returns XACCESSABLE_OK on success, or a negative XACCESSABLE_RESULT value.
XACCESSABLE_API int __cdecl ShowAccessibilityTree(void);

// Return the current number of QQ conversation-list items, or a negative error.
XACCESSABLE_API int __cdecl GetQQChatCount(void);

// Copy conversation items into caller-owned memory, in top-to-bottom order.
// Returns the total number of items found (which can exceed capacity), or a
// negative XACCESSABLE_RESULT. items may be NULL and capacity 0 to query size.
XACCESSABLE_API int __cdecl GetQQChats(XACCESSABLE_CHAT_ITEM* items, int capacity);

// Copy one zero-based conversation item. Returns 1 on success, 0 when index is
// out of range, or a negative XACCESSABLE_RESULT on error.
XACCESSABLE_API int __cdecl GetQQChatByIndex(int index, XACCESSABLE_CHAT_ITEM* item);

// Copy the logged-in user's own nickname from the top profile bar.
// Returns the number of UTF-16 code units excluding the terminating NUL, or a
// negative XACCESSABLE_RESULT. name may be NULL and capacity 0 to query length.
// When capacity is too small, the output is truncated and NUL-terminated, but
// the return value is still the full required length.
XACCESSABLE_API int __cdecl GetQQSelfName(wchar_t* name, int capacity);

#ifdef __cplusplus
}
#endif
