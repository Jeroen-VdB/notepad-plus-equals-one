// Test plugin for the Rust host. It is compiled against the unmodified
// Notepad++ plugin headers, so it checks the binary interface that existing
// plugins rely on: exports, NppData, FuncItem, NPPM_* messages, notifications
// and docking. Results are written to <plugins config dir>\NppAbiTest.log.
//
// Build (MinGW-w64):
//   x86_64-w64-mingw32-g++ -shared -O1 -static -municode \
//     -I../../../scintilla/include -I../../../PowerEditor/src/MISC/PluginsManager \
//     -I../../../PowerEditor/src/WinControls/DockingWnd -I../../../PowerEditor/src \
//     NppAbiTest.cpp -o NppAbiTest.dll -lgdi32 -lshell32

#include <windows.h>
#include <shlobj.h>
#include <cstdio>
#include <cwchar>
#include <string>

#include "PluginInterface.h"
#include "Docking.h"
#include "dockingResource.h"
#include "menuCmdID.h"

namespace
{
NppData npp;
HINSTANCE module = nullptr;
FILE* logFile = nullptr;
HWND panel = nullptr;
int notifications[32] = {};

void insertHello();
void showPanel();
void dumpInfo();

ShortcutKey helloKey{ true, true, true, 'H' };
FuncItem items[4];

void log(const wchar_t* format, ...)
{
	if (!logFile)
		return;
	va_list args;
	va_start(args, format);
	vfwprintf(logFile, format, args);
	va_end(args);
	fputwc(L'\n', logFile);
	fflush(logFile);
}

HWND currentScintilla()
{
	int which = -1;
	::SendMessage(npp._nppHandle, NPPM_GETCURRENTSCINTILLA, 0, reinterpret_cast<LPARAM>(&which));
	return which == 0 ? npp._scintillaMainHandle : npp._scintillaSecondHandle;
}

void insertHello()
{
	::SendMessage(currentScintilla(), SCI_REPLACESEL, 0, reinterpret_cast<LPARAM>("Hello from plugin\n"));
}

LRESULT CALLBACK panelProc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp)
{
	switch (msg)
	{
		case WM_PAINT:
		{
			PAINTSTRUCT ps;
			HDC dc = ::BeginPaint(hwnd, &ps);
			RECT rc;
			::GetClientRect(hwnd, &rc);
			::FillRect(dc, &rc, static_cast<HBRUSH>(::GetStockObject(LTGRAY_BRUSH)));
			::SetBkMode(dc, TRANSPARENT);
			::DrawTextW(dc, L"Plugin panel content", -1, &rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
			::EndPaint(hwnd, &ps);
			return 0;
		}
		case WM_NOTIFY:
		{
			const NMHDR* hdr = reinterpret_cast<const NMHDR*>(lp);
			if (hdr->hwndFrom == npp._nppHandle)
				log(L"panel notify code=%d", static_cast<int>(LOWORD(hdr->code)));
			return 0;
		}
	}
	return ::DefWindowProcW(hwnd, msg, wp, lp);
}

void showPanel()
{
	if (!panel)
	{
		WNDCLASSW wc{};
		wc.lpfnWndProc = panelProc;
		wc.hInstance = module;
		wc.lpszClassName = L"NppAbiTestPanel";
		::RegisterClassW(&wc);
		panel = ::CreateWindowExW(0, wc.lpszClassName, L"", WS_POPUP, 0, 0, 200, 200, npp._nppHandle, nullptr, module, nullptr);

		static tTbData data{};
		data.hClient = panel;
		data.pszName = L"ABI test panel";
		data.dlgID = 1;
		data.uMask = DWS_DF_CONT_RIGHT;
		data.pszModuleName = L"NppAbiTest.dll";
		::SendMessage(npp._nppHandle, NPPM_DMMREGASDCKDLG, 0, reinterpret_cast<LPARAM>(&data));
		HWND found = reinterpret_cast<HWND>(::SendMessage(npp._nppHandle, NPPM_DMMGETPLUGINHWNDBYNAME,
			reinterpret_cast<WPARAM>(L"ABI test panel"), reinterpret_cast<LPARAM>(L"NppAbiTest.dll")));
		log(L"panel registered, lookup %ls", found == panel ? L"ok" : L"FAILED");
	}
	::SendMessage(npp._nppHandle, NPPM_DMMSHOW, 0, reinterpret_cast<LPARAM>(panel));
	log(L"panel shown, visible=%d parentIsNpp=%d", ::IsWindowVisible(panel), ::GetParent(panel) == npp._nppHandle);
}

void dumpInfo()
{
	HWND h = npp._nppHandle;
	wchar_t buf[MAX_PATH] = {};

	LRESULT version = ::SendMessage(h, NPPM_GETNPPVERSION, TRUE, 0);
	log(L"version=%d.%d", static_cast<int>(HIWORD(version)), static_cast<int>(LOWORD(version)));
	::SendMessage(h, NPPM_GETFULLCURRENTPATH, MAX_PATH, reinterpret_cast<LPARAM>(buf));
	log(L"fullCurrentPath=%ls", buf);
	::SendMessage(h, NPPM_GETFILENAME, MAX_PATH, reinterpret_cast<LPARAM>(buf));
	log(L"fileName=%ls", buf);
	::SendMessage(h, NPPM_GETEXTPART, MAX_PATH, reinterpret_cast<LPARAM>(buf));
	log(L"extPart=%ls", buf);
	::SendMessage(h, NPPM_GETCURRENTWORD, MAX_PATH, reinterpret_cast<LPARAM>(buf));
	log(L"currentWord=%ls", buf);
	log(L"line=%d column=%d", static_cast<int>(::SendMessage(h, NPPM_GETCURRENTLINE, 0, 0)),
		static_cast<int>(::SendMessage(h, NPPM_GETCURRENTCOLUMN, 0, 0)));
	log(L"nbOpenFiles=%d", static_cast<int>(::SendMessage(h, NPPM_GETNBOPENFILES, 0, ALL_OPEN_FILES)));

	LRESULT len = ::SendMessage(h, NPPM_GETPLUGINSCONFIGDIR, 0, 0);
	std::wstring dir(static_cast<size_t>(len) + 1, L'\0');
	::SendMessage(h, NPPM_GETPLUGINSCONFIGDIR, dir.size(), reinterpret_cast<LPARAM>(dir.data()));
	log(L"pluginsConfigDir(len %d)=%ls", static_cast<int>(len), dir.c_str());

	int lang = -1;
	::SendMessage(h, NPPM_GETCURRENTLANGTYPE, 0, reinterpret_cast<LPARAM>(&lang));
	::SendMessage(h, NPPM_GETLANGUAGENAME, static_cast<WPARAM>(lang), reinterpret_cast<LPARAM>(buf));
	log(L"langType=%d name=%ls", lang, buf);

	LRESULT id = ::SendMessage(h, NPPM_GETCURRENTBUFFERID, 0, 0);
	LRESULT pos = ::SendMessage(h, NPPM_GETPOSFROMBUFFERID, static_cast<WPARAM>(id), MAIN_VIEW);
	LRESULT back = ::SendMessage(h, NPPM_GETBUFFERIDFROMPOS, static_cast<WPARAM>(pos & 0x3FFFFFFF), pos >> 30);
	::SendMessage(h, NPPM_GETFULLPATHFROMBUFFERID, static_cast<WPARAM>(id), reinterpret_cast<LPARAM>(buf));
	log(L"bufferId roundtrip=%ls path=%ls", back == id ? L"ok" : L"FAILED", buf);
	log(L"encoding=%d format=%d", static_cast<int>(::SendMessage(h, NPPM_GETBUFFERENCODING, static_cast<WPARAM>(id), 0)),
		static_cast<int>(::SendMessage(h, NPPM_GETBUFFERFORMAT, static_cast<WPARAM>(id), 0)));

	int cmd = 0, marker = 0, indicator = 0;
	LRESULT okCmd = ::SendMessage(h, NPPM_ALLOCATECMDID, 3, reinterpret_cast<LPARAM>(&cmd));
	LRESULT okMarker = ::SendMessage(h, NPPM_ALLOCATEMARKER, 2, reinterpret_cast<LPARAM>(&marker));
	LRESULT okIndic = ::SendMessage(h, NPPM_ALLOCATEINDICATOR, 1, reinterpret_cast<LPARAM>(&indicator));
	log(L"allocate cmd=%d(%d) marker=%d(%d) indicator=%d(%d)", cmd, static_cast<int>(okCmd), marker,
		static_cast<int>(okMarker), indicator, static_cast<int>(okIndic));

	log(L"darkMode=%d bookmarkId=%d macroStatus=%d", static_cast<int>(::SendMessage(h, NPPM_ISDARKMODEENABLED, 0, 0)),
		static_cast<int>(::SendMessage(h, NPPM_GETBOOKMARKID, 0, 0)),
		static_cast<int>(::SendMessage(h, NPPM_GETCURRENTMACROSTATUS, 0, 0)));

	HMENU pluginMenu = reinterpret_cast<HMENU>(::SendMessage(h, NPPM_GETMENUHANDLE, NPPPLUGINMENU, 0));
	log(L"pluginMenu=%ls items=%d", pluginMenu ? L"ok" : L"NULL", pluginMenu ? ::GetMenuItemCount(pluginMenu) : -1);
	log(L"cmdIds=%d,%d,%d", items[0]._cmdID, items[1]._cmdID, items[2]._cmdID);

	ShortcutKey key{};
	LRESULT hasKey = ::SendMessage(h, NPPM_GETSHORTCUTBYCMDID, static_cast<WPARAM>(items[0]._cmdID), reinterpret_cast<LPARAM>(&key));
	log(L"shortcut=%d ctrl=%d alt=%d shift=%d key=%c", static_cast<int>(hasKey), key._isCtrl, key._isAlt, key._isShift, key._key);

	// Direct Scintilla access, the way every plugin edits text.
	HWND sci = currentScintilla();
	log(L"sciLength=%d sciIsWindow=%d", static_cast<int>(::SendMessage(sci, SCI_GETLENGTH, 0, 0)), ::IsWindow(sci));

	// Menu command through the host.
	::SendMessage(h, NPPM_MENUCOMMAND, 0, IDM_FILE_NEW);
	log(L"after IDM_FILE_NEW nbOpenFiles=%d", static_cast<int>(::SendMessage(h, NPPM_GETNBOPENFILES, 0, ALL_OPEN_FILES)));

	log(L"notifications ready=%d bufferActivated=%d fileOpened=%d tbModification=%d charAdded=%d modified=%d", notifications[0],
		notifications[1], notifications[2], notifications[3], notifications[4], notifications[5]);
}
}

BOOL APIENTRY DllMain(HINSTANCE instance, DWORD reason, LPVOID)
{
	if (reason == DLL_PROCESS_ATTACH)
		module = instance;
	return TRUE;
}

extern "C" __declspec(dllexport) BOOL isUnicode()
{
	return TRUE;
}

extern "C" __declspec(dllexport) void setInfo(NppData data)
{
	npp = data;
	wcscpy(items[0]._itemName, L"Insert Hello");
	items[0]._pFunc = insertHello;
	items[0]._pShKey = &helloKey;
	wcscpy(items[1]._itemName, L"Show Panel");
	items[1]._pFunc = showPanel;
	wcscpy(items[2]._itemName, L"-SEPARATOR-");
	wcscpy(items[3]._itemName, L"Dump Info");
	items[3]._pFunc = dumpInfo;
	items[3]._init2Check = true;
}

extern "C" __declspec(dllexport) const wchar_t* getName()
{
	return L"ABI Test";
}

extern "C" __declspec(dllexport) FuncItem* getFuncsArray(int* count)
{
	*count = 4;
	return items;
}

extern "C" __declspec(dllexport) void beNotified(SCNotification* n)
{
	switch (n->nmhdr.code)
	{
		case NPPN_READY:
		{
			++notifications[0];
			wchar_t dir[MAX_PATH] = {};
			::SendMessage(npp._nppHandle, NPPM_GETPLUGINSCONFIGDIR, MAX_PATH, reinterpret_cast<LPARAM>(dir));
			::SHCreateDirectoryExW(nullptr, dir, nullptr);
			std::wstring path = std::wstring(dir) + L"\\NppAbiTest.log";
			logFile = _wfopen(path.c_str(), L"w, ccs=UTF-8");
			log(L"ready nppHandle=%d main=%d second=%d", ::IsWindow(npp._nppHandle), ::IsWindow(npp._scintillaMainHandle),
				::IsWindow(npp._scintillaSecondHandle));
			break;
		}
		case NPPN_BUFFERACTIVATED: ++notifications[1]; break;
		case NPPN_FILEOPENED: ++notifications[2]; break;
		case NPPN_TBMODIFICATION: ++notifications[3]; break;
		case SCN_CHARADDED: ++notifications[4]; break;
		case SCN_MODIFIED: ++notifications[5]; break;
		case NPPN_SHUTDOWN:
			log(L"shutdown");
			if (logFile)
				fclose(logFile);
			logFile = nullptr;
			break;
	}
}

extern "C" __declspec(dllexport) LRESULT messageProc(UINT, WPARAM, LPARAM)
{
	return TRUE;
}
