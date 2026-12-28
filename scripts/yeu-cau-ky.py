#!/usr/bin/env python3
"""Ghi "yêu cầu nhận dạng" của app ra dạng nhị phân mà macOS hiểu:

    identifier "local.x-agents" and certificate leaf = H"<sha1 của chứng chỉ>"

macOS nhớ các quyền bạn đã cấp (Trợ năng, Ghi màn hình…) theo yêu cầu này. Nó không nhắc tới nội dung file, nên bản
mới ký cùng chứng chỉ vẫn giữ nguyên quyền, khỏi phải cấp lại sau mỗi lần cập nhật.

    yeu-cau-ky.py <file pem chứa chứng chỉ> <mã app> <file ra>
"""
import base64, hashlib, re, struct, sys

pem, name, out = open(sys.argv[1]).read(), sys.argv[2].encode(), sys.argv[3]
found = re.search(r"-----BEGIN CERTIFICATE-----(.*?)-----END CERTIFICATE-----", pem, re.S)
leaf = hashlib.sha1(base64.b64decode(found[1])).digest()

def data(b):
    return struct.pack(">I", len(b)) + b + b"\0" * (-len(b) % 4)

AND, IDENT, ANCHOR = 6, 2, 4  # opAnd, opIdent, opAnchorHash với ô 0 là chứng chỉ ngoài cùng
rule = struct.pack(">II", AND, IDENT) + data(name) + struct.pack(">Ii", ANCHOR, 0) + data(leaf)
one = struct.pack(">III", 0xFADE0C00, 12 + len(rule), 1) + rule
open(out, "wb").write(one)
print(f'identifier "{name.decode()}" and certificate leaf = H"{leaf.hex()}"')
