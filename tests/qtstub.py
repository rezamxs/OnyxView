"""Minimal PySide6 stand-in so univiewer/app.py can be IMPORTED and MainWindow
CONSTRUCTED without Qt. It checks Python-level logic only (names, arguments,
call order) — not Qt behaviour. Everything unknown is a universal dummy."""
import sys, types

class _Any:
    def __init__(self, *a, **k): pass
    def __getattr__(self, n):
        if n.startswith("__"): raise AttributeError(n)
        v = _Any(); self.__dict__[n] = v; return v          # cached: same object each access
    def __call__(self, *a, **k): return _Any()
    def __iter__(self): return iter(())
    def __bool__(self): return True
    def __int__(self): return 0
    def __float__(self): return 0.0
    def __index__(self): return 0
    def __len__(self): return 0
    def __contains__(self, x): return False
    def __enter__(self): return self
    def __exit__(self, *a): return False
    def _num(self, o=None): return _Any()
    __add__ = __radd__ = __sub__ = __rsub__ = __mul__ = __rmul__ = _num
    __truediv__ = __rtruediv__ = __floordiv__ = __rfloordiv__ = __mod__ = __neg__ = _num
    __or__ = __ror__ = __and__ = __rand__ = __invert__ = _num
    def __lt__(self, o): return False
    __le__ = __gt__ = __ge__ = __lt__
    def __eq__(self, o): return self is o
    __hash__ = object.__hash__

class _Meta(type):
    def __getattr__(cls, n):
        if n.startswith("__"): raise AttributeError(n)
        v = _Any(); setattr(cls, n, v); return v            # cached enum-like access

class _QObj(metaclass=_Meta):
    def __init__(self, *a, **k): pass
    def __getattr__(self, n):
        if n.startswith("__"): raise AttributeError(n)
        v = _Any(); self.__dict__[n] = v; return v

def _cls(name, base=_QObj, **attrs):
    return _Meta(name, (base,), attrs)

# ---------------------------------------------------------------- recorders
class State:
    instances = {}            # class name -> count of constructions
    timers = []
def _counted(name, base=_QObj, **attrs):
    def init(self, *a, **k):
        State.instances[name] = State.instances.get(name, 0) + 1
    return _Meta(name, (base,), dict(attrs, __init__=init))

class QSettings:
    store = {}
    def __init__(self, *a, **k): pass
    def value(self, key, default=None, type=None):
        v = QSettings.store.get(key, default)
        if type is bool: return bool(v) if not isinstance(v, str) else v.lower() == "true"
        if type is float:
            try: return float(v)
            except Exception: return 0.0
        if type is str: return "" if v is None else str(v)
        return v
    def setValue(self, key, v): QSettings.store[key] = v
    def remove(self, key): QSettings.store.pop(key, None)

class _Sig:
    def __init__(self): self.slots = []
    def connect(self, f): self.slots.append(f)
    def disconnect(self, f=None): pass
    def emit(self, *a): [f(*a) for f in list(self.slots)]

class QTimer(_QObj):
    singles = []
    def __init__(self, *a, **k):
        self.timeout = _Sig(); self._iv = 0; self.running = False; self.starts = 0
        State.timers.append(self)
    def setInterval(self, v): self._iv = int(v)
    def interval(self): return self._iv
    def start(self, *a): self.running = True; self.starts += 1
    def stop(self): self.running = False
    def isActive(self): return self.running
    def setSingleShot(self, v): pass
    @staticmethod
    def singleShot(ms, fn=None): QTimer.singles.append(fn)

class QApplication(_QObj):
    @staticmethod
    def doubleClickInterval(): return 500

class _Pt:
    def __init__(self, x=0, y=0): self._x, self._y = x, y
    def x(self): return self._x
    def y(self): return self._y
    def __eq__(self, o): return isinstance(o, _Pt) and (o._x, o._y) == (self._x, self._y)
    def __ne__(self, o): return not self.__eq__(o)
    __hash__ = object.__hash__
class QCursor(_QObj):
    cur = _Pt(10, 10)
    @staticmethod
    def pos(): return QCursor.cur

class _Style:
    @staticmethod
    def sliderValueFromPosition(mn, mx, pos, span, upside=False):
        for v in (mn, mx, pos, span):
            assert isinstance(v, int), f"PySide6-style strictness: int expected, got {type(v).__name__}"
        return mn + round((mx - mn) * max(0, min(pos, span)) / max(1, span))
QStyle = _cls("QStyle", sliderValueFromPosition=staticmethod(_Style.sliderValueFromPosition))

class QMediaPlayer(_QObj):
    def __init__(self, *a, **k):
        State.instances["QMediaPlayer"] = State.instances.get("QMediaPlayer", 0) + 1
        self.positionChanged = _Sig(); self.durationChanged = _Sig()
        self.mediaStatusChanged = _Sig(); self.errorOccurred = _Sig()
        self.calls = []
    def setSource(self, u): self.calls.append(("setSource", u))
    def play(self): self.calls.append("play")
    def stop(self): self.calls.append("stop")
    def pause(self): self.calls.append("pause")
    def position(self): return 0
    def duration(self): return 0
    def playbackState(self): return 0
    def setPlaybackRate(self, r): pass
class QAudioOutput(_QObj):
    def __init__(self, *a, **k): State.instances["QAudioOutput"] = State.instances.get("QAudioOutput", 0) + 1
class QVideoWidget(_QObj):
    def __init__(self, *a, **k): State.instances["QVideoWidget"] = State.instances.get("QVideoWidget", 0) + 1

class _Act:
    def __init__(self, text): self.text = text; self.triggered = _Sig(); self.enabled = True
    def setEnabled(self, v): self.enabled = bool(v)
class QMenu(_QObj):
    last = None
    def __init__(self, *a, **k):
        self.actions = []; self.subs = []; self.popped = None; self.closed = 0; self.enabled = True
        QMenu.last = self if not a or not isinstance(a[0], QMenu) else QMenu.last
    def addAction(self, text): a = _Act(text); self.actions.append(a); return a
    def addMenu(self, title):
        m = QMenu(); m.title = title; self.subs.append(m); return m
    def addSeparator(self): self.actions.append(_Act("---"))
    def setEnabled(self, v): self.enabled = bool(v)
    def popup(self, pos): self.popped = pos
    def close(self): self.closed += 1

class QLineEdit(_QObj):
    default_text = ""
    def __init__(self, *a, **k): self._t = ""; self.textChanged = _Sig(); self.returnPressed = _Sig()
    def setText(self, t): self._t = t
    def text(self): return QLineEdit.default_text or self._t
class QDialog(_QObj):
    result = 1
    def __init__(self, *a, **k): pass

def _dialog_exec(self):
    return QDialog.result            # Qt's modal API is literally named exec()

QDialog.exec = _dialog_exec
class QPushButton(_QObj):
    def __init__(self, *a, **k): self.clicked = _Sig(); self.text = a[0] if a and isinstance(a[0], str) else ""
class QImageReader(_QObj):
    allocation = None
    @staticmethod
    def setAllocationLimit(v): QImageReader.allocation = v

def install():
    def mod(name, **attrs):
        # Build the stub module with explicit setattr — every attribute is
        # a named, static stub class, no bulk __dict__ injection.
        m = types.ModuleType(name)
        for key, value in attrs.items():
            setattr(m, key, value)
        def _getattr(n, _m=m):                       # PEP 562: any other Qt class -> dummy class
            if n.startswith("__"): raise AttributeError(n)
            c = _cls(n); setattr(_m, n, c); return c
        m.__getattr__ = _getattr
        sys.modules[name] = m; return m
    core_names = ["QEasingCurve","QEvent","QPoint","QPropertyAnimation","QSize","Qt","QThreadPool","QUrl","QObject","QRunnable"]
    core = {n: _cls(n) for n in core_names}
    core.update(QSettings=QSettings, QTimer=QTimer, Signal=lambda *a, **k: _Sig())
    mod("PySide6"); mod("PySide6.QtCore", **core)
    mod("PySide6.QtNetwork", QLocalServer=_cls("QLocalServer"), QLocalSocket=_cls("QLocalSocket"))
    gui = {n: _cls(n) for n in ["QAction","QGuiApplication","QIcon","QImage","QKeySequence","QPalette","QPixmap","QShortcut","QTransform"]}
    gui.update(QCursor=QCursor, QImageReader=QImageReader)
    mod("PySide6.QtGui", **gui)
    mod("PySide6.QtSvg")
    mod("PySide6.QtMultimedia", QMediaPlayer=QMediaPlayer, QAudioOutput=QAudioOutput, QMediaMetaData=_cls("QMediaMetaData"))
    mod("PySide6.QtMultimediaWidgets", QVideoWidget=QVideoWidget)
    wnames = ["QFileDialog","QHBoxLayout","QLabel","QListWidget","QListWidgetItem","QMainWindow","QScrollArea",
              "QSizePolicy","QSlider","QSplitter","QStackedWidget","QStyledItemDelegate","QToolBar","QVBoxLayout","QWidget",
              "QFrame","QStyleOptionSlider"]
    w = {n: _cls(n) for n in wnames}
    w.update(QApplication=QApplication, QDialog=QDialog, QLineEdit=QLineEdit, QMenu=QMenu, QPushButton=QPushButton, QStyle=QStyle)
    mod("PySide6.QtWidgets", **w)
