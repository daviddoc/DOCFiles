"""Dos servidores FTP de prueba en este equipo, sin cifrar (2123) y cifrado (2124): usuario ana, clave clave."""
import os
import subprocess
import sys

from pyftpdlib.authorizers import DummyAuthorizer
from pyftpdlib.handlers import FTPHandler, TLS_FTPHandler
from pyftpdlib.servers import FTPServer

root, tls = os.path.abspath(sys.argv[1]), len(sys.argv) > 2
os.makedirs(root, exist_ok=True)
users = DummyAuthorizer()
users.add_user("ana", "clave", root, perm="elradfmwMT")
handler = TLS_FTPHandler if tls else FTPHandler
handler.authorizer = users
if tls:
    pem = os.path.join(os.path.dirname(root), "prueba.pem")
    subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "9", "-subj", "/CN=prueba", "-keyout", pem, "-out", pem + ".crt"], check=True)
    with open(pem, "a") as f, open(pem + ".crt") as c:
        f.write(c.read())
    handler.certfile = pem
    handler.tls_control_required = handler.tls_data_required = True
FTPServer(("127.0.0.1", 2124 if tls else 2123), handler).serve_forever()
