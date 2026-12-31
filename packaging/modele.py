"""Prépare le modèle de la recherche par le sens pour tous les processeurs x64.

    python modele.py modele-d-origine.onnx model.onnx

Sans les instructions VNNI, présentes seulement sur les processeurs récents, multiplier deux
entiers de 8 bits déborde et fausse tout. Ce script :

- réduit les poids de 8 à 7 bits, en entiers signés : leurs produits ne débordent plus ;
- remet en virgule flottante les produits de deux valeurs calculées, qui ne sont pas des poids.

Seul le format ONNX est lu, à la main : aucune bibliothèque à installer.
"""

import struct
import sys

MESSAGE, VARINT = 2, 0
UINT8, INT8 = 2, 3


def varint(data, at):
    value = shift = 0
    while True:
        byte = data[at]
        at += 1
        value |= (byte & 127) << shift
        shift += 7
        if byte < 128:
            return value, at


def encode(value):
    out = b""
    while value > 127:
        out += bytes([value & 127 | 128])
        value >>= 7
    return out + bytes([value])


def fields(data, at, end):
    """Numéro, valeur ou place, début et fin de chaque champ."""
    while at < end:
        start = at
        tag, at = varint(data, at)
        kind = tag & 7
        if kind == VARINT:
            place = at
            value, at = varint(data, at)
            yield tag >> 3, value, place, at, start
        else:
            size = {5: 4, 1: 8}.get(kind)
            if size is None:
                size, at = varint(data, at)
            yield tag >> 3, (at, at + size), at, at + size, start
            at += size


class Tensor:
    """Constante du modèle. Les champs utiles : 2 type, 5 entiers, 4 réels, 9 octets bruts."""

    def __init__(self, data, span):
        self.at = {}
        for number, value, place, _, _ in fields(data, *span):
            self.at.setdefault(number, (value, place))
        begin, end = self.at[8][0]
        self.name = bytes(data[begin:end]).decode()

    def make_signed(self, data):
        value, place = self.at[2]
        assert value in (UINT8, INT8)
        data[place] = INT8

    def bytes_at(self, data):
        """Place et longueur de chaque entier, brut ou de longueur variable."""
        if 9 in self.at:
            return [(k, 1) for k in range(*self.at[9][0])]
        out, (at, end) = [], self.at[5][0]
        while at < end:
            _, after = varint(data, at)
            out.append((at, after - at))
            at = after
        return out


def text(data, span):
    return bytes(data[span[0] : span[1]]).decode()


def shrink_weights(data, tensors, nodes):
    count = 0
    products = [n["in"] for n in nodes if n["op"] == "MatMulInteger"]
    for name, zero in sorted({(i[1], i[3]) for i in products if i[1] in tensors}):
        weights, zeros = tensors[name], tensors[zero]
        scale = tensors[name.removesuffix("_quantized") + "_scale"]
        signed = weights.at[2][0] == INT8
        read = lambda x: x - 256 if signed and x > 127 else x
        begin, end = weights.at[9][0]
        first, last = scale.at.get(9, scale.at.get(4))[0]
        places = zeros.bytes_at(data)
        columns = len(places)
        scales = struct.unpack(f"<{(last - first) // 4}f", data[first:last])
        assert len(scales) == columns, name
        old = bytes(data[begin:end])
        new = bytearray(old)
        tables = {}
        for column, (place, size) in enumerate(places):
            middle = read(varint(data, place)[0] if 9 not in zeros.at else data[place])
            if middle not in tables:
                half = lambda x: max(-64, min(63, round((read(x) - middle) / 2)))
                tables[middle] = bytes(half(x) & 255 for x in range(256))
            new[column::columns] = old[column::columns].translate(tables[middle])
            # Le zéro garde sa longueur : rien ne se décale dans le fichier.
            for k in range(size):
                data[place + k] = 128 if k < size - 1 else 0
        weights.make_signed(data)
        zeros.make_signed(data)
        data[begin:end] = new
        data[first:last] = struct.pack(f"<{columns}f", *(2 * s for s in scales))
        count += 1
    return count


def main(source, target):
    with open(source, "rb") as file:
        data = bytearray(file.read())
    graph = next(value for number, value, *_ in fields(data, 0, len(data)) if number == 7)
    tensors, nodes, others = {}, [], []
    for number, value, _, end, start in fields(data, *graph):
        if number == 1:
            node = {"in": [], "out": [], "op": "", "name": "", "at": (start, end)}
            for part, span, *_ in fields(data, *value):
                if part in (1, 2):
                    node["in" if part == 1 else "out"].append(text(data, span))
                elif part in (3, 4):
                    node["name" if part == 3 else "op"] = text(data, span)
            nodes.append(node)
        else:
            others.append((start, end))
            if number == 5:
                tensor = Tensor(data, value)
                tensors[tensor.name] = tensor
    weights = shrink_weights(data, tensors, nodes)

    made = {name: node for node in nodes for name in node["out"]}
    users = {}
    for node in nodes:
        for name in node["in"]:
            users.setdefault(name, []).append(node)
    dropped, replaced = set(), {}
    for node in nodes:
        if node["op"] != "MatMulInteger" or node["in"][1] in tensors:
            continue
        sources = [made[name] for name in node["in"][:2]]
        assert all(s["op"] == "DynamicQuantizeLinear" for s in sources)
        (cast,) = users[node["out"][0]]
        (scale,) = users[cast["out"][0]]
        assert (cast["op"], scale["op"]) == ("Cast", "Mul")
        body = b""
        parts = [(1, sources[0]["in"][0]), (1, sources[1]["in"][0]), (2, scale["out"][0])]
        for part, value in parts + [(3, node["name"] + "_float"), (4, "MatMul")]:
            value = value.encode()
            body += bytes([part << 3 | MESSAGE]) + encode(len(value)) + value
        replaced[id(scale)] = bytes([1 << 3 | MESSAGE]) + encode(len(body)) + body
        dropped |= {id(node), id(cast)}

    kept = [replaced.get(id(n), data[slice(*n["at"])]) for n in nodes if id(n) not in dropped]
    body = b"".join(kept) + b"".join(data[slice(*span)] for span in others)
    with open(target, "wb") as file:
        for number, _, _, end, start in fields(data, 0, len(data)):
            if number == 7:
                file.write(bytes([7 << 3 | MESSAGE]) + encode(len(body)) + body)
            else:
                file.write(data[start:end])
    print(f"{weights} matrices sur 7 bits, {len(replaced)} produits en virgule flottante")
    assert weights and replaced


if __name__ == "__main__":
    main(*sys.argv[1:])
