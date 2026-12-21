// Ground masks identify copper electrically reachable from the source.
// Keep support for reports saved before layer_grids was introduced.
export type GroundGrid = { layer: string; z_nm?: number; mv: number[]; mask: boolean[] };
export type GroundData = {
  copper_layers?: string[];
  layer_grids?: GroundGrid[];
  unreached_layers?: string[];
  top_mv?: number[];
  top_mask?: boolean[];
  bottom_mv?: number[];
  bottom_mask?: boolean[];
};

export function groundGrids(data: GroundData): GroundGrid[] {
  if (data.layer_grids !== undefined) return data.layer_grids;
  const result: GroundGrid[] = [];
  if (data.top_mv && data.top_mask?.some(Boolean))
    result.push({ layer: 'F.Cu', mv: data.top_mv, mask: data.top_mask });
  if (data.bottom_mv && data.bottom_mask?.some(Boolean))
    result.push({ layer: 'B.Cu', mv: data.bottom_mv, mask: data.bottom_mask });
  return result;
}
