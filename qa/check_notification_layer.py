"""Read native z-order only for the disposable test application's own window."""
import ctypes as c
from ctypes import wintypes as w
import sys,json
u=c.windll.user32
u.SetProcessDpiAwarenessContext.argtypes=[w.HANDLE];u.SetProcessDpiAwarenessContext(w.HANDLE(-4))
pid=int(sys.argv[1]);windows=[]
u.GetWindow.argtypes=[w.HWND,w.UINT];u.GetWindow.restype=w.HWND
u.GetWindowRect.argtypes=[w.HWND,c.POINTER(w.RECT)]
u.GetWindowThreadProcessId.argtypes=[w.HWND,c.POINTER(w.DWORD)]
u.IsWindowVisible.argtypes=[w.HWND]
u.GetParent.restype=w.HWND
callback=c.WINFUNCTYPE(w.BOOL,w.HWND,w.LPARAM)
@callback
def enum(hwnd,_):
    owner=w.DWORD();u.GetWindowThreadProcessId(hwnd,c.byref(owner))
    if owner.value==pid:windows.append(hwnd)
    return True
u.EnumWindows(enum,0)
def title(hwnd):
    buf=c.create_unicode_buffer(256);u.GetWindowTextW(hwnd,buf,256);return buf.value
def cls(hwnd):
    buf=c.create_unicode_buffer(256);u.GetClassNameW(hwnd,buf,256);return buf.value
def rect(hwnd):
    r=w.RECT();u.GetWindowRect(hwnd,c.byref(r));return [r.left,r.top,r.right,r.bottom]
if '--cancel-save' in sys.argv:
    import time
    dialog=None
    for attempt in range(100):
        windows.clear();u.EnumWindows(enum,0)
        matches=[h for h in windows if cls(h)=='#32770' and u.IsWindowVisible(h)]
        if matches:
            assert len(matches)==1;dialog=matches[0];break
        time.sleep(.05)
    assert dialog,'No Save As dialog belonging to the test process appeared'
    u.SendMessageW.argtypes=[w.HWND,w.UINT,w.WPARAM,w.LPARAM];u.SendMessageW.restype=w.LPARAM
    u.SendMessageW(dialog,0x111,2,0)
    print(json.dumps({'ownedSavePromptSeen':True,'canceled':True}));sys.exit(0)
root=next(h for h in windows if title(h)=='AccountDeck')
children=[];h=u.GetWindow(root,5)
while h:
    if u.IsWindowVisible(h):children.append({'hwnd':h,'class':cls(h),'rect':rect(h)})
    h=u.GetWindow(h,2)
# The notification is the small bottom-right child; websites occupy the content region.
r=rect(root);small=[(i,x) for i,x in enumerate(children) if 250<=x['rect'][2]-x['rect'][0]<=1000 and 100<=x['rect'][3]-x['rect'][1]<=400]
large=[(i,x) for i,x in enumerate(children) if x['rect'][3]-x['rect'][1]>400]
assert len(small)==1,children
above=bool(large) and small[0][0]<min(i for i,_ in large)
if len(sys.argv)>2:
    # PrintWindow captures this test-owned window without reading another application's pixels.
    from PIL import Image
    g=c.windll.gdi32;g.CreateCompatibleDC.restype=w.HDC;g.CreateCompatibleBitmap.restype=w.HBITMAP;g.SelectObject.restype=w.HANDLE;u.GetDC.restype=w.HDC
    g.CreateCompatibleDC.argtypes=[w.HDC];g.CreateCompatibleBitmap.argtypes=[w.HDC,c.c_int,c.c_int];g.SelectObject.argtypes=[w.HDC,w.HANDLE];g.DeleteObject.argtypes=[w.HANDLE];g.DeleteDC.argtypes=[w.HDC];u.GetDC.argtypes=[w.HWND];u.ReleaseDC.argtypes=[w.HWND,w.HDC];u.PrintWindow.argtypes=[w.HWND,w.HDC,w.UINT]
    g.GetDIBits.argtypes=[w.HDC,w.HBITMAP,w.UINT,w.UINT,c.c_void_p,c.c_void_p,w.UINT]
    width,height=r[2]-r[0],r[3]-r[1];dc=u.GetDC(root);mem=g.CreateCompatibleDC(dc);bitmap=g.CreateCompatibleBitmap(dc,width,height);old=g.SelectObject(mem,bitmap)
    u.PrintWindow(root,mem,2)
    class Header(c.Structure):_fields_=[('size',w.DWORD),('width',w.LONG),('height',w.LONG),('planes',w.WORD),('bits',w.WORD),('compression',w.DWORD),('imageSize',w.DWORD),('x',w.LONG),('y',w.LONG),('used',w.DWORD),('important',w.DWORD)]
    info=Header(c.sizeof(Header),width,-height,1,32,0,0,0,0,0,0);buf=c.create_string_buffer(width*height*4);g.GetDIBits(mem,bitmap,0,height,buf,c.byref(info),0);Image.frombytes('RGB',(width,height),buf.raw,'raw','BGRX').save(sys.argv[2]);g.SelectObject(mem,old);g.DeleteObject(bitmap);g.DeleteDC(mem);u.ReleaseDC(root,dc)
print(json.dumps({'notificationAboveWebsite':above,'childrenFrontToBack':[{'class':x['class'],'rect':x['rect']} for x in children]}))
