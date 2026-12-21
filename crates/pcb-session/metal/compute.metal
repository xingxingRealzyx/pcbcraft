#include <metal_stdlib>
using namespace metal;

// One work item per control volume. Boundary conductances are zero.
kernel void thermal(device const float *g [[buffer(0)]], device const float *src [[buffer(1)]],
                    device float *dst [[buffer(2)]], constant uint2 &size [[buffer(3)]],
                    uint i [[thread_position_in_grid]]) {
    uint k = 6*i, x=i%size.x, y=i/size.x;
    float p = g[k+5];
    if (x>0) p += g[k]*src[i-1];
    if (x+1<size.x) p += g[k+1]*src[i+1];
    if (y>0) p += g[k+2]*src[i-size.x];
    if (y+1<size.y) p += g[k+3]*src[i+size.x];
    dst[i] = p*g[k+4];
}

// Exact Biot-Savart integral over a finite filament. All lengths in mm.
// 1e-7 * 1e3 mm/m * 1e6 microtesla/tesla = 100.
kernel void near_field(device const float *lines [[buffer(0)]], device const float *probes [[buffer(1)]],
                 device float *dst [[buffer(2)]], constant uint &count [[buffer(3)]],
                 uint i [[thread_position_in_grid]]) {
    float3 position=float3(probes[3*i],probes[3*i+1],probes[3*i+2]);
    float3 field=0.0f;
    for (uint n=0;n<count;n++){
        uint j=7*n;
        float3 a=position-float3(lines[j],lines[j+1],lines[j+2]);
        float3 b=position-float3(lines[j+3],lines[j+4],lines[j+5]);
        float ma=length(a), mb=length(b);
        // Rationalize |a||b|+a·b near anti-parallel endpoint vectors.
        // The old direct sum lost the entire near field on long traces.
        float3 delta=float3(lines[j]-lines[j+3],lines[j+1]-lines[j+4],lines[j+2]-lines[j+5]);
        float3 normal=cross(a,delta);
        float product=ma*mb, projection=dot(a,b);
        float sum=projection<0.f ? dot(normal,normal)/(product-projection) : product+projection;
        float div=product*sum;
        if(div>1e-16f) field+=normal*(100.f*lines[j+6]*(ma+mb)/div);
    }
    dst[i]=length(field);
}
