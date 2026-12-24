"""CONFIDE network guard, loaded automatically by every Python process the app
starts for text processing (it is on PYTHONPATH as sitecustomize).

Restricts common Python socket calls to loopback. Native code and independent
processes require separate controls. This module is not an OS sandbox.

Downloads happen in a separate process started without this guard, and only
after the user approves them.
"""
import ipaddress
import os
import socket

os.environ.setdefault("HF_HUB_OFFLINE", "1")
os.environ.setdefault("TRANSFORMERS_OFFLINE", "1")
os.environ.setdefault("HF_DATASETS_OFFLINE", "1")
os.environ.setdefault("HF_HUB_DISABLE_TELEMETRY", "1")
os.environ.setdefault("DO_NOT_TRACK", "1")


class NetworkBlocked(OSError):
    pass


def _is_local(address):
    host = address[0] if isinstance(address, tuple) else address
    if isinstance(host, bytes):
        host = host.decode(errors="ignore")
    if not isinstance(host, str):
        return False
    if host in ("localhost", ""):
        return True
    try:
        return ipaddress.ip_address(host.split("%")[0]).is_loopback
    except ValueError:
        return False


_connect = socket.socket.connect
_connect_ex = socket.socket.connect_ex


def _guarded_connect(self, address):
    if self.family == getattr(socket, "AF_UNIX", None) or _is_local(address):
        return _connect(self, address)
    raise NetworkBlocked("CONFIDE: network access is disabled while processing text")


def _guarded_connect_ex(self, address):
    if self.family == getattr(socket, "AF_UNIX", None) or _is_local(address):
        return _connect_ex(self, address)
    raise NetworkBlocked("CONFIDE: network access is disabled while processing text")


_getaddrinfo = socket.getaddrinfo


def _guarded_getaddrinfo(host, *args, **kwargs):
    if host is None or _is_local((host,)):
        return _getaddrinfo(host, *args, **kwargs)
    raise NetworkBlocked("CONFIDE: name lookups are disabled while processing text")


socket.socket.connect = _guarded_connect
socket.socket.connect_ex = _guarded_connect_ex
socket.getaddrinfo = _guarded_getaddrinfo
socket.create_connection.__globals__["getaddrinfo"] = _guarded_getaddrinfo


def _check_destination(sock, address):
    if sock.family != getattr(socket, "AF_UNIX", None) and not _is_local(address):
        raise NetworkBlocked("CONFIDE: non-local destination")


_sendto = socket.socket.sendto


def _guarded_sendto(self, data, *args):
    if args:
        _check_destination(self, args[-1])
    return _sendto(self, data, *args)


socket.socket.sendto = _guarded_sendto

if hasattr(socket.socket, "sendmsg"):
    _sendmsg = socket.socket.sendmsg

    def _guarded_sendmsg(self, buffers, ancdata=(), flags=0, address=None):
        if address is not None:
            _check_destination(self, address)
        return _sendmsg(self, buffers, ancdata, flags, address)

    socket.socket.sendmsg = _guarded_sendmsg
