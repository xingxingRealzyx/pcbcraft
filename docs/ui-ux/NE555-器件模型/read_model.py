#!/usr/bin/env python3
"""Read a PCBCraft component manifest and its verified, local resources as JSON."""
import argparse
import bisect
import csv
import hashlib
import io
import json
import math
import sys
from decimal import Decimal, InvalidOperation
from pathlib import Path

# Keep inspection read-only when this bundle is opened from a writable directory.
sys.dont_write_bytecode = True
from verify import FACETS, parse_json, portable_asset, verify


CURVES = ('time', 'freq')


class QueryError(Exception):
    def __init__(self, code, message, **fields):
        super().__init__(message)
        self.info = {'code': code, 'message': message, **fields}


class Parser(argparse.ArgumentParser):
    def error(self, message):
        raise QueryError('invalid_arguments', message)


def object_json(raw, location):
    try:
        value = parse_json(raw)
        if not isinstance(value, dict):
            raise ValueError('The JSON root must be an object.')
        # Also reject exponent overflow or nonfinite numbers anywhere in metadata.
        json.dumps(value, allow_nan=False)
        return value
    except (ValueError, UnicodeError) as exc:
        raise QueryError('invalid_json', str(exc), path=location) from exc


def decimal_number(text, location):
    try:
        number = Decimal(text)
        if not number.is_finite() or not math.isfinite(float(number)):
            raise ValueError('Expected a finite numeric coordinate or channel value.')
        return number
    except (InvalidOperation, ValueError, TypeError, OverflowError) as exc:
        raise QueryError('invalid_number', 'Expected a finite number.', path=location) from exc


def json_number(value):
    return int(value) if value == value.to_integral_value() else float(value)


def read_resource(root, descriptor):
    relpath = descriptor['path']
    local = portable_asset(root, relpath)
    if not local.is_file():
        raise QueryError('resource_missing', 'The referenced file is missing.', path=relpath)
    # Hash the same bytes that the reader decodes below.
    raw = local.read_bytes()
    actual = hashlib.sha256(raw).hexdigest()
    if actual != descriptor['sha256']:
        raise QueryError('hash_mismatch', 'Resource SHA-256 differs from the manifest.',
                         path=relpath, expected=descriptor['sha256'], actual=actual)
    return raw


def read_table(raw, binding):
    axis = binding['axis']['key']
    columns = [axis, *(field['key'] for field in binding['channels'])]
    reader = csv.DictReader(io.StringIO(raw.decode('utf-8-sig'), newline=''), strict=True)
    if reader.fieldnames != columns or len(set(columns)) != len(columns):
        raise QueryError('column_mismatch', 'CSV columns must match the declared axis and channels in order.',
                         path=binding['source']['path'], expected=columns, actual=reader.fieldnames)
    parsed = []
    for record in reader:
        if None in record or any(cell is None for cell in record.values()):
            raise QueryError('invalid_csv', 'Incorrect number of fields.', row=reader.line_num)
        row = {key: decimal_number(record[key], f'row {reader.line_num}/{key}') for key in columns}
        if parsed and row[axis] < parsed[-1][axis]:
            raise QueryError('unsorted_axis', 'Coordinates must be nondecreasing.', row=reader.line_num)
        parsed.append(row)
    if not parsed:
        raise QueryError('empty_curve', 'CSV contains no samples.', path=binding['source']['path'])
    return parsed


def pick_sample(rows, binding, query):
    axis = binding['axis']
    channel_names = [c['key'] for c in binding['channels']]
    coords = [row[axis['key']] for row in rows]
    if not coords[0] <= query <= coords[-1]:
        raise QueryError('out_of_range', 'Requested coordinate is outside the sampled interval.',
                         requested=json_number(query), range=[json_number(coords[0]), json_number(coords[-1])],
                         unit=axis['unit'])
    index = bisect.bisect_left(coords, query)
    ordered_step = binding.get('interpolation') == 'left_step_with_ordered_edges'
    if coords[index] == query:
        match = 'exact'
    elif ordered_step:
        index -= 1
        match = 'preceding_step'
    else:
        if query - coords[index-1] <= coords[index] - query:
            index -= 1
        match = 'nearest_lower_on_tie'
    actual = coords[index]
    first, last = bisect.bisect_left(coords, actual), bisect.bisect_right(coords, actual)
    candidates = [{name: json_number(row[name]) for name in channel_names} for row in rows[first:last]]
    sample = dict(requested=json_number(query), actual=json_number(actual),
                  distance=json_number(abs(query-actual)), unit=axis['unit'], match=match,
                  units={field['key']:field['unit'] for field in (axis, *binding['channels'])})
    if len(candidates) == 1:
        sample['values'] = candidates[0]
    else:
        sample['ordered_values'] = candidates
        if ordered_step:
            sample.update(values=candidates[-1], edge_policy='post_edge_last_record')
    return sample


def read_facet(root, key, binding, query, detail):
    if not isinstance(binding, dict) or binding.get('status') in ('missing', None):
        raise QueryError('facet_missing', 'This facet has no bound resource.')
    if binding['status'] != 'ready':
        raise QueryError('facet_unavailable', 'This facet is not ready.', status=binding['status'])
    raw = read_resource(root, binding['source'])
    summary = {'status': 'ready', 'path': binding['source']['path'], 'format': binding['source']['format']}
    result = {'properties': binding}
    if key in ('symbol', 'land'):
        geometry = object_json(raw, binding['source']['path'])
        if key == 'symbol':
            summary.update(symbol_id=binding['symbol_id'], pin_count=len(geometry['pins']))
        else:
            summary.update(footprint_id=binding['footprint_id'], pad_count=len(geometry['pads']))
        summary['unit'] = geometry['unit']
        if detail:
            result['geometry'] = geometry
    elif key == 'body':
        summary.update(footprint_id=binding['footprint_id'], coordinate_unit=binding['coordinate_unit'])
    else:
        rows = read_table(raw, binding)
        summary.update(dataset_id=binding['dataset_id'], data_class=binding['data_class'],
                       sample_count=len(rows), axis=binding['axis'],
                       domain_range=binding['domain_range'])
        if detail and query is not None:
            result['sample'] = pick_sample(rows, binding, query)
        elif detail:
            result['rows'] = [{k: json_number(v) for k,v in row.items()} for row in rows]
    return result if detail else summary


def query_model(path, key, requested):
    validation = verify(path)
    diagnostics = [item for item in validation['diagnostics'] if not key or item.get('facet') in (None, key)]
    result = {'ok': not diagnostics, 'id': validation['component_id'], 'revision': validation['revision'],
              'ready_count': validation['ready_count'], 'complete': validation['complete']}
    if key:
        result['facet'] = key

    def attach_errors():
        result.update(ok=False, diagnostics=diagnostics, error=diagnostics[0])

    if any('facet' not in item for item in diagnostics):
        attach_errors()
        return result
    manifest = object_json(path.read_bytes(), str(path))
    summary = {}
    for facet in [key] if key else FACETS:
        entry = manifest['facets'].get(facet)
        issues = [item for item in diagnostics if item.get('facet') == facet]
        if issues:
            status = entry.get('status') if isinstance(entry, dict) else 'missing'
            if status not in ('missing','needs_review'):
                status = 'unverified' if all(item['code']=='DEPENDENCY_UNVERIFIED' for item in issues) else 'invalid'
            summary[facet] = {'status':status, 'diagnostics':issues}
            continue
        try:
            portion = read_facet(path.parent, facet, entry, requested, bool(key))
            if key:
                result.update(portion)
            else:
                summary[facet] = portion
        except (QueryError, KeyError, ValueError, TypeError, OSError, UnicodeError, csv.Error) as exc:
            info = exc.info if isinstance(exc, QueryError) else {'code':'invalid_resource', 'message':str(exc)}
            diagnostics.append({'facet':facet, **info})
            summary[facet] = {'status':'invalid'}
    if not key:
        result['facets'] = summary
    if diagnostics:
        attach_errors()
    return result


def main(argv=None):
    parser = Parser(description=__doc__)
    parser.add_argument('--manifest', type=Path, default=Path(__file__).resolve().with_name('component.json'))
    parser.add_argument('--facet', choices=FACETS, help='return the complete binding for one facet')
    parser.add_argument('--at', help='look up a sampled point in the declared time or frequency axis units')
    try:
        args = parser.parse_args(argv)
        if args.at is not None and args.facet not in CURVES:
            raise QueryError('invalid_arguments','--at requires --facet time or --facet freq.')
        requested = decimal_number(args.at, '--at') if args.at is not None else None
        result = query_model(args.manifest.resolve(), args.facet, requested)
    except (QueryError, OSError, TypeError, ValueError, KeyError) as exc:
        info = exc.info if isinstance(exc, QueryError) else {'code':'invalid_manifest', 'message':str(exc)}
        result = {'ok':False, 'error':info}
    print(json.dumps(result, ensure_ascii=False, allow_nan=False, separators=(',', ':')))
    return 0 if result['ok'] else 2


if __name__ == '__main__':
    sys.exit(main())
