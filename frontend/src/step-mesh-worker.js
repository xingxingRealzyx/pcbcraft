function meshData(m) {
  const positions = new Float32Array(m.attributes.position.array);
  const indices = new Uint32Array(m.index.array);
  // Existing unstyled solid fallback [0.57, 0.62, 0.67] converted from sRGB.
  const color = m.color ?? [0.284647, 0.342392, 0.406448];
  let vertexColors;
  // occt-import-js allocates distinct vertices per B-rep face. Preserve the
  // indexed geometry and use one draw call, even for many differently styled faces.
  for (const face of m.brep_faces ?? []) {
    if (!face.color || face.last < face.first || face.color.every((v, i) => v === color[i]))
      continue;
    if (!vertexColors) {
      vertexColors = new Float32Array(positions.length);
      for (let i = 0; i < positions.length; i += 3) vertexColors.set(color, i);
    }
    // first/last are inclusive triangle indices, not offsets in the index array.
    for (let i = face.first * 3; i < (face.last + 1) * 3; i++)
      vertexColors.set(face.color, indices[i] * 3);
  }
  return { name: m.name, color, positions, indices, vertexColors };
}

self.onmessage = async ({ data }) => {
  try {
    importScripts(data.engine);
    const occt = await self.occtimportjs({ locateFile: () => data.wasm });
    const result = occt.ReadStepFile(new TextEncoder().encode(data.step), {
      linearUnit: 'millimeter',
      linearDeflectionType: 'bounding_box_ratio',
      linearDeflection: 0.001,
      angularDeflection: 0.4,
    });
    if (!result.success || !result.meshes.length) throw Error('STEP 中没有可显示的实体');
    const meshes = result.meshes.map(meshData);
    self.postMessage(
      { meshes },
      meshes.flatMap((m) => {
        const buffers = [m.positions.buffer, m.indices.buffer];
        if (m.vertexColors) buffers.push(m.vertexColors.buffer);
        return buffers;
      }),
    );
  } catch (error) {
    self.postMessage({ error: String(error) });
  }
};
