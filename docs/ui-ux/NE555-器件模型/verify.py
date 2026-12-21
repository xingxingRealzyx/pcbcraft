#!/usr/bin/env python3
"""Offline verifier for PCBCraft component records. Outputs one JSON report.

Usage: python3 verify.py [component.json]
Exit 0 = complete, 1 = record/resource diagnostics, 2 = unreadable input.
The three bundled schemas also work with external JSON Schema 2020-12 validators.
"""
import argparse
import csv
import hashlib
import io
import json
import math
from pathlib import Path, PurePosixPath
import re
import sys

FACETS = ('symbol', 'land', 'body', 'time', 'freq')
SCHEMAS = Path(__file__).resolve().parent
FORMATS = {'symbol': 'pcbcraft.symbol/1', 'land': 'pcbcraft.land/1',
           'body': 'ISO 10303-21 STEP', 'time': 'text/csv', 'freq': 'text/csv'}


def parse_json(raw):
    def unique_pairs(pairs):
        obj = {}
        for key, value in pairs:
            if key in obj:
                raise ValueError('duplicate JSON member: '+key)
            obj[key] = value
        return obj

    def invalid(value):
        raise ValueError('non-finite JSON number: '+value)

    return json.loads(raw, object_pairs_hook=unique_pairs, parse_constant=invalid)


def pointer(path, token):
    return path + '/' + str(token).replace('~', '~0').replace('/', '~1')


def number(value):
    return isinstance(value, (int, float)) and not isinstance(value, bool) and (
        isinstance(value, int) or math.isfinite(value))


def schema_issues(schema, value, path=''):
    """Evaluate all validation keywords used by the shipped schemas, offline."""
    kind = schema.get('type')
    types = {'object': isinstance(value, dict), 'array': isinstance(value, list),
             'string': isinstance(value, str), 'number': number(value)}
    if kind and not types[kind]:
        yield path, 'expected '+kind
        return
    if 'const' in schema and value != schema['const']:
        yield path, 'expected constant '+str(schema['const'])
    if 'enum' in schema and value not in schema['enum']:
        yield path, 'unknown value; expected one of '+', '.join(schema['enum'])
    if isinstance(value, dict):
        props = schema.get('properties', {})
        for key in schema.get('required', []):
            if key not in value:
                yield pointer(path, key), 'required member missing'
        for key, item in value.items():
            if key in props:
                yield from schema_issues(props[key], item, pointer(path, key))
            elif schema.get('additionalProperties') is False:
                yield pointer(path, key), 'unknown member'
    if 'if' in schema and not list(schema_issues(schema['if'], value, path)):
        yield from schema_issues(schema['then'], value, path)
    if isinstance(value, str):
        if len(value) < schema.get('minLength', 0):
            yield path, 'string too short'
        if 'pattern' in schema and not re.search(schema['pattern'], value):
            yield path, 'string does not match '+schema['pattern']
    if isinstance(value, list):
        if len(value) < schema.get('minItems', 0) or len(value) > schema.get('maxItems', len(value)):
            yield path, 'array length outside allowed range'
        if 'items' in schema:
            for i, item in enumerate(value):
                yield from schema_issues(schema['items'], item, pointer(path, i))
    if number(value) and 'exclusiveMinimum' in schema and value <= schema['exclusiveMinimum']:
        yield path, 'must be greater than '+str(schema['exclusiveMinimum'])


def portable_asset(root, name):
    relative = PurePosixPath(name)
    if relative.is_absolute() or '..' in relative.parts or not relative.parts:
        raise ValueError('expected a relative path inside the package')
    full = root.joinpath(*relative.parts).resolve()
    try:
        full.relative_to(root)
    except ValueError:
        raise ValueError('resource resolves outside the package') from None
    return full


def validate_csv(raw, record):
    axis = record['axis']
    columns = [axis['key']] + [c['key'] for c in record['channels']]
    if len(set(columns)) != len(columns):
        raise ValueError('axis and channel keys must be distinct')
    rows = csv.reader(io.StringIO(raw.decode('utf-8-sig'), newline=''), strict=True)
    if next(rows, None) != columns:
        raise ValueError('CSV columns differ from declared axis / channel keys')
    last = None
    first = None
    total = 0
    for line, row in enumerate(rows, 2):
        if len(row) != len(columns):
            raise ValueError('wrong number of columns at CSV row '+str(line))
        values = [float(x) for x in row]
        if not all(math.isfinite(v) for v in values):
            raise ValueError('non-finite sample at CSV row '+str(line))
        x = values[0]
        if record['axis_scale'] == 'log10' and x <= 0:
            raise ValueError('non-positive point on the log axis')
        if last is not None:
            step = record['interpolation'] == 'left_step_with_ordered_edges'
            if x < last or (x == last and not step):
                raise ValueError('unordered axis samples at CSV row '+str(line))
        if first is None:
            first = x
        last = x
        total += 1
    lo, hi = record['domain_range']
    if total < 2 or lo >= hi or not math.isclose(first, lo) or not math.isclose(last, hi):
        raise ValueError('samples do not span the declared domain')


def validate_step(raw):
    text = raw.decode('ascii').strip()
    required = ('HEADER;', 'FILE_SCHEMA(', 'DATA;', 'ENDSEC;')
    if not (text.startswith('ISO-10303-21;') and text.endswith('END-ISO-10303-21;')
            and all(token in text for token in required)):
        raise ValueError('expected an ISO 10303-21 STEP envelope')
    if not re.search(r'SI_UNIT\(\s*\.MILLI\.\s*,\s*\.METRE\.\s*\)', text):
        raise ValueError('STEP resource is not declared in millimetres')
    if not re.search(r'\b(MANIFOLD_SOLID_BREP|FACETED_BREP|BREP_WITH_VOIDS)\s*\(', text):
        raise ValueError('no boundary-representation solid found in the STEP file')


def placed_xyz(local, angles_deg, offset):
    x,y,z = local
    a,b,c = map(math.radians, angles_deg)
    y,z = y*math.cos(a)-z*math.sin(a), y*math.sin(a)+z*math.cos(a)
    x,z = x*math.cos(b)+z*math.sin(b), -x*math.sin(b)+z*math.cos(b)
    x,y = x*math.cos(c)-y*math.sin(c), x*math.sin(c)+y*math.cos(c)
    return tuple(v+shift for v,shift in zip((x,y,z),offset))


def validate_registration(body, land):
    pads = {p['id']:p['xy_mm'] for p in land['pads']}
    anchors = body['contact_anchors']
    ids = [a['pad_id'] for a in anchors]
    if len(set(ids)) != len(ids) or land['pin1_pad'] not in ids:
        return 'registration requires distinct pads including the pin-1 pad'
    for anchor in anchors:
        ident = anchor['pad_id']
        if ident not in pads:
            return 'unknown registration pad '+ident
        xy = pads[ident]
        placed = placed_xyz(anchor['xyz_mm'], body['rotation_xyz'], body['translation_xyz'])
        if math.dist(placed, (xy[0],xy[1],0)) > body['registration_tolerance_mm']:
            return 'transformed contact anchor is outside tolerance for pad '+ident
    return None


def verify(manifest_path):
    manifest = Path(manifest_path).resolve()
    out = dict(component_id=None, revision=None, complete=False, ready_count=0,
               total=len(FACETS), diagnostics=[])
    bad = set()

    def issue(code, path, message, facet=None):
        item = {'code': code, 'path': path, 'message': message}
        if facet in FACETS:
            item['facet'] = facet
            bad.add(facet)
        out['diagnostics'].append(item)

    try:
        doc = parse_json(manifest.read_bytes())
        schema = parse_json((SCHEMAS/'component.schema.json').read_bytes())
    except (OSError, ValueError, UnicodeError) as exc:
        issue('INPUT_UNREADABLE', '', str(exc))
        return out
    if isinstance(doc, dict):
        out.update(component_id=doc.get('id') if isinstance(doc.get('id'),str) else None,
                   revision=doc.get('revision') if isinstance(doc.get('revision'),str) else None)
    for path, reason in schema_issues(schema, doc):
        parts = path.split('/')
        facet = parts[2] if len(parts) > 2 and parts[1] == 'facets' else None
        issue('SCHEMA_INVALID', path, reason, facet)
    if not isinstance(doc, dict) or not isinstance(doc.get('facets'), dict):
        return out

    facets = doc['facets']
    contents = {}
    for name in FACETS:
        path = '/facets/'+name
        entry = facets.get(name)
        if not isinstance(entry, dict):
            bad.add(name)
            continue
        if entry.get('status') in ('missing', 'needs_review'):
            issue('FACET_MISSING' if entry['status'] == 'missing' else 'FACET_NEEDS_REVIEW',
                  path+'/status', 'this facet is '+entry['status'], name)
        if name in bad:
            continue
        source = entry['source']
        if source['format'] != FORMATS[name]:
            issue('FORMAT_UNSUPPORTED', path+'/source/format', 'unexpected format for this facet', name)
            continue
        try:
            file = portable_asset(manifest.parent, source['path'])
            raw = file.read_bytes()
        except (ValueError, OSError, RuntimeError) as exc:
            issue('RESOURCE_UNREADABLE', path+'/source/path', str(exc), name)
            continue
        if hashlib.sha256(raw).hexdigest() != source['sha256']:
            issue('HASH_MISMATCH', path+'/source/sha256', 'resource content differs from the recorded SHA-256', name)
            continue
        try:
            if name in ('symbol', 'land'):
                obj = parse_json(raw)
                definition = parse_json((SCHEMAS/(name+'.schema.json')).read_bytes())
                for location, reason in schema_issues(definition, obj):
                    issue('ASSET_SCHEMA_INVALID', path+'/source/path',
                          source['path']+'#'+location+' '+reason, name)
                if name in bad:
                    continue
                key = 'symbol_id' if name == 'symbol' else 'footprint_id'
                if obj[key] != entry[key]:
                    raise ValueError('asset object identifier differs from the manifest')
                items = obj['pins' if name == 'symbol' else 'pads']
                identifiers = [x['id'] for x in items]
                if len(identifiers) != len(set(identifiers)):
                    raise ValueError('duplicate pin or pad identifier')
                if name == 'land' and obj['pin1_pad'] not in identifiers:
                    raise ValueError('pin-1 marker refers to an unknown pad')
                if name == 'symbol':
                    x1,y1,x2,y2 = obj['body']['bounds_xy']
                    if x1 >= x2 or y1 >= y2:
                        raise ValueError('invalid symbol body bounds')
                contents[name] = obj
            elif name == 'body':
                validate_step(raw)
            else:
                validate_csv(raw, entry)
        except (KeyError, ValueError, OSError, OverflowError, UnicodeError, csv.Error) as exc:
            issue('CONTENT_INVALID', path+'/source/path', str(exc), name)

    pin_ids = {pin['id'] for pin in contents.get('symbol', {}).get('pins', [])}
    pad_ids = {pad['id'] for pad in contents.get('land', {}).get('pads', [])}
    if pad_ids and not pin_ids:
        issue('DEPENDENCY_UNVERIFIED','/facets/land/pin_pad_map',
              'symbol pins unavailable; pin-to-pad mapping is unverified', 'land')
    if pin_ids and pad_ids and 'land' not in bad:
        mapping = facets['land']['pin_pad_map']
        pairs = {(r['symbol_pin'],r['land_pad']) for r in mapping}
        if (len(pairs) != len(mapping) or {p[0] for p in pairs} != pin_ids
                or {p[1] for p in pairs} != pad_ids):
            issue('PIN_PAD_MAPPING', '/facets/land/pin_pad_map',
                  'mapping must cover the declared pins and pads without duplicate pairs', 'land')
    if 'body' not in bad:
        if 'land' not in contents:
            issue('DEPENDENCY_UNVERIFIED', '/facets/body/footprint_id',
                  'footprint geometry unavailable; 3D registration is unverified', 'body')
        elif facets['body']['footprint_id'] != contents['land']['footprint_id']:
            issue('PLACEMENT_REFERENCE', '/facets/body/footprint_id', 'unknown footprint reference', 'body')
        else:
            problem = validate_registration(facets['body'], contents['land'])
            if problem:
                issue('PLACEMENT_ALIGNMENT','/facets/body/contact_anchors',problem,'body')
    for name in ('time', 'freq'):
        if name in bad:
            continue
        if not pin_ids:
            issue('DEPENDENCY_UNVERIFIED', '/facets/'+name+'/channels',
                  'symbol pins unavailable; channel pin references are unverified', name)
            continue
        for i, channel in enumerate(facets[name]['channels']):
            for ref in ('signal_pin', 'reference_pin'):
                if channel[ref] not in pin_ids:
                    issue('CHANNEL_REFERENCE', '/facets/%s/channels/%s/%s' % (name,i,ref),
                          'unknown symbol pin '+channel[ref], name)
    out['ready_count'] = sum(
        name not in bad and isinstance(facets.get(name),dict) and facets[name].get('status')=='ready'
        for name in FACETS)
    out['complete'] = out['ready_count'] == len(FACETS) and not out['diagnostics']
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('manifest', nargs='?', default=str(SCHEMAS/'component.json'))
    result = verify(parser.parse_args().manifest)
    print(json.dumps(result, ensure_ascii=False, allow_nan=False))
    if any(x['code'] == 'INPUT_UNREADABLE' for x in result['diagnostics']):
        return 2
    return 0 if result['complete'] else 1


if __name__ == '__main__':
    sys.exit(main())
