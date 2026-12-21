import { MM, type Diagnostic } from './model';
import { simulationText } from './simulationText';

// Keep the complete native message in the report. For measured minima use the
// numerical fields instead of parsing localized text to recover dimensions.
const checks: Record<string, string> = {
  JLC_ASYMMETRIC: 'Outer copper thicknesses differ. Confirm a custom stackup.',
  JLC_BGA: 'BGA pad diameter is below the process limit.',
  JLC_BGA_FINISH: 'Use ENIG for this BGA pad diameter.',
  JLC_COPPER: 'Nominal copper thickness is unavailable for this layer and stackup.',
  JLC_COPPER_GRAPHIC: 'Check copper graphics for electrical clearance and board-edge violations.',
  JLC_DRILL: 'Mechanical drill diameter is outside the supported range.',
  JLC_DRILL_SPAN: 'Invalid drill layer pair.',
  JLC_EDGE: 'Insufficient copper clearance to the routed edge.',
  JLC_FINISH: 'HASL is unavailable for this layer count or thickness.',
  JLC_HDI: 'Blind, buried or microvias require a separate HDI process.',
  JLC_HOLE_GAP: 'Insufficient drill-to-drill clearance.',
  JLC_IMPEDANCE:
    'Impedance is out of tolerance or unavailable. Review the target and reference plane.',
  JLC_IMPEDANCE_TOLERANCE: 'Confirm the requested impedance tolerance with the fabricator.',
  JLC_INK_MASK: 'Ink filling requires mask coverage on both sides.',
  JLC_LAYERS: 'Use an even copper layer count from 2 to 64.',
  JLC_MASK_GAP: 'Insufficient mask dam clearance for the chosen color and copper.',
  JLC_MASK_GRAPHIC: 'Review custom mask openings and exposed copper.',
  JLC_MASK_REVIEW: 'Confirm mask dams for this color and copper with the fabricator.',
  JLC_OUTLINE: 'Review the board outline.',
  JLC_PAD_TRACE: 'Insufficient pad-to-track clearance.',
  JLC_PAIR_GAP: 'Measured differential pair spacing differs from the declared gap.',
  JLC_REFERENCE: 'The reference plane does not cover the entire route.',
  JLC_RING: 'Annular ring width is below the process limit.',
  JLC_SILK: 'Review silkscreen geometry.',
  JLC_SILK_GAP: 'Insufficient silkscreen clearance.',
  JLC_SILK_HEIGHT: 'Silkscreen character height is too small.',
  JLC_SILK_WIDTH: 'Silkscreen stroke is too thin.',
  JLC_SIZE: 'Board dimensions are outside the process range.',
  JLC_SLOT_LENGTH: 'Slot length is below the process limit.',
  JLC_SLOT_RATIO: 'Slot length is less than twice its width.',
  JLC_SLOT_WIDTH: 'Slot width is below the process limit.',
  JLC_SMALL_DRILL: 'Confirm small drill capability, fill and extra cost.',
  JLC_SPACING: 'Copper spacing is below the process limit.',
  JLC_STACK_REVIEW: 'Confirm dielectric thicknesses and material with the fabricator.',
  JLC_THICKNESS: 'FR-4 thickness must be between 0.4 and 4.8 mm.',
  JLC_TRACE: 'Trace width is below the process limit.',
  JLC_UNCOUPLED: 'Review uncoupled differential segments separately.',
  JLC_VIA_FILL: 'Review the selected via fill and supported drill sizes.',
  JLC_VIA_IN_PAD:
    'Drill overlaps an SMD pad. Move it or select resin or copper fill with a plated cap.',
  SMT_BOM_FIELD: 'Check the value and footprint in the BOM.',
  SMT_CENTER_ESTIMATED: 'Pick center estimated from pads.',
  SMT_CPL_SPAN: 'Pick center span exceeds board dimensions.',
  SMT_DUPLICATE_REF: 'Duplicate designator.',
  SMT_EMPTY: 'No SMT parts. Review paste openings and exclusions, or select PCB only.',
  SMT_EXCLUDED_OVERRIDE: 'An excluded part has placement overrides.',
  SMT_FLAG: 'Assembly exclusion flag must be a boolean.',
  SMT_LARGE_PASTE: 'Review stencil windowing for the large paste aperture.',
  SMT_LCSC_MISSING: 'The library has no LCSC part number.',
  SMT_LCSC_VALUE: 'Board value differs from the part linked to the LCSC number.',
  SMT_LIBRARY_DATA: 'Invalid assembly metadata in the library.',
  SMT_ORIENTATION_PREVIEW: 'LCSC source verified. Check polarity and rotation in the placement preview.',
  SMT_ORIGIN_REVIEW: 'Body center or bottom-side mirroring uncertain. Check the footprint origin before placement.',
  SMT_STEP_CENTER: 'Center estimated from the registered STEP body. Confirm placement and pickup.',
  SMT_OUTSIDE: 'Pick center outside board outline.',
  SMT_PASTE_MISSING: 'No matching paste aperture. Check stencil and side.',
  SMT_POLARITY_PAD: 'The polarity pad does not identify a unique land.',
  SMT_POLARITY_REVIEW: 'Confirm the polarity pad.',
  SMT_REFERENCE: 'Invalid designator for SMT.',
  SMT_ROTATION_REVIEW: 'Confirm the placement rotation offset.',
  SMT_UNKNOWN_REF: 'Assembly settings reference a missing part.',
};

export function manufacturingText(
  d: Diagnostic & {
    actual_nm?: number;
    required_nm?: number;
    mask_layer?: string;
    pad_label?: string;
  },
) {
  if (document.documentElement.lang !== 'en') return d.message;
  if (d.code === 'VIA_MASK_CLEARANCE' && d.actual_nm != null && d.required_nm != null) {
    return [
      d.pad_label,
      d.mask_layer,
      `Drill to SMD mask gap ${d.actual_nm / 1000} µm is below the project limit of ${d.required_nm / 1000} µm.`,
    ]
      .filter(Boolean)
      .join(' · ');
  }
  if (!Object.hasOwn(checks, d.code)) return simulationText(d.message) ?? d.message;
  const part =
    d.code.startsWith('SMT_') && d.message.includes(' · ') ? d.message.split(' · ')[0] + ' · ' : '';
  const limit =
    d.actual_nm != null && d.required_nm != null
      ? ' ' + d.actual_nm / MM + ' mm < ' + d.required_nm / MM + ' mm.'
      : '';
  return part + checks[d.code] + limit;
}
