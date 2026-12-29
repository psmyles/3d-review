#pragma clang diagnostic ignored "-Wmissing-prototypes"
#pragma clang diagnostic ignored "-Wmissing-braces"

#include <metal_stdlib>
#include <simd/simd.h>

using namespace metal;

template<typename T, size_t Num>
struct spvUnsafeArray
{
    T elements[Num ? Num : 1];
    
    thread T& operator [] (size_t pos) thread
    {
        return elements[pos];
    }
    constexpr const thread T& operator [] (size_t pos) const thread
    {
        return elements[pos];
    }
    
    device T& operator [] (size_t pos) device
    {
        return elements[pos];
    }
    constexpr const device T& operator [] (size_t pos) const device
    {
        return elements[pos];
    }
    
    constexpr const constant T& operator [] (size_t pos) const constant
    {
        return elements[pos];
    }
    
    threadgroup T& operator [] (size_t pos) threadgroup
    {
        return elements[pos];
    }
    constexpr const threadgroup T& operator [] (size_t pos) const threadgroup
    {
        return elements[pos];
    }
};

struct PaletteEntry
{
    float4 r0;
    float4 r1;
    float4 r2;
};

struct DeformLane
{
    uint influence_first;
    uint influence_count;
    uint morph_first;
    uint morph_count;
};

struct deform_lanes
{
    DeformLane lanes[1];
};

struct MorphEntry
{
    uint shape;
    float px;
    float py;
    float pz;
    float nx;
    float ny;
    float nz;
};

struct morph_deltas
{
    MorphEntry morphs[1];
};

struct MorphWeight
{
    float value;
};

struct morph_weights
{
    MorphWeight weights[1];
};

struct InfluenceEntry
{
    uint entry;
    float weight;
};

struct deform_influences
{
    InfluenceEntry influences[1];
};

struct PaletteEntry_1
{
    float4 r0;
    float4 r1;
    float4 r2;
};

struct deform_palette
{
    PaletteEntry_1 palette[1];
};

struct LineVertex
{
    float px;
    float py;
    float pz;
    uint normal;
    float u;
    float v;
    uint tangent;
    uint color;
};

struct line_vertices
{
    LineVertex line_vertex[1];
};

struct scene_vs
{
    float4x4 view_projection;
    float4x4 inv_view_projection;
    float4 render_options;
    float4 camera_position;
    float4 env_params;
    float4 projection_params;
    float4x4 view;
    float4 selection_color;
};

struct line_params
{
    float4 params;
    float4 dense;
};

constant spvUnsafeArray<float2, 6> _464 = spvUnsafeArray<float2, 6>({ float2(0.0, -1.0), float2(1.0, -1.0), float2(1.0), float2(0.0, -1.0), float2(1.0), float2(0.0, 1.0) });

struct main0_out
{
    float4 v_line [[user(locn0)]];
    float4 v_color [[user(locn1)]];
    float4 gl_Position [[position]];
};

static inline __attribute__((always_inline))
uint4 deform_lane(thread const uint& vertex0, const device deform_lanes& _91)
{
    return uint4(_91.lanes[vertex0].influence_first, _91.lanes[vertex0].influence_count, _91.lanes[vertex0].morph_first, _91.lanes[vertex0].morph_count);
}

static inline __attribute__((always_inline))
float3 palette_point(thread const PaletteEntry& m, thread const float3& p)
{
    float4 _125 = float4(p, 1.0);
    return float3(dot(m.r0, _125), dot(m.r1, _125), dot(m.r2, _125));
}

static inline __attribute__((always_inline))
float3 palette_direction(thread const PaletteEntry& m, thread const float3& v)
{
    return float3(dot(m.r0.xyz, v), dot(m.r1.xyz, v), dot(m.r2.xyz, v));
}

static inline __attribute__((always_inline))
void apply_deform(thread const uint4& lane, thread float3& position, thread float3& normal, thread float3& tangent, const device morph_deltas& _186, const device morph_weights& _218, const device deform_influences& _281, const device deform_palette& _298)
{
    bool _166 = dot(normal, normal) > 9.9999999600419720025001879548654e-13;
    for (uint m = 0u; m < lane.w; m++)
    {
        uint _191 = lane.z + m;
        position += (float3(_186.morphs[_191].px, _186.morphs[_191].py, _186.morphs[_191].pz) * _218.weights[_186.morphs[_191].shape].value);
        if (_166)
        {
            normal += (float3(_186.morphs[_191].nx, _186.morphs[_191].ny, _186.morphs[_191].nz) * _218.weights[_186.morphs[_191].shape].value);
        }
    }
    if (lane.y == 0u)
    {
        return;
    }
    float3 blended_position = float3(0.0);
    float3 blended_normal = float3(0.0);
    float3 blended_tangent = float3(0.0);
    float total = 0.0;
    for (uint i = 0u; i < lane.y; i++)
    {
        uint _285 = lane.x + i;
        PaletteEntry _743 = PaletteEntry{ _298.palette[_281.influences[_285].entry].r0, _298.palette[_281.influences[_285].entry].r1, _298.palette[_281.influences[_285].entry].r2 };
        PaletteEntry param = _743;
        float3 param_1 = position;
        blended_position += (palette_point(param, param_1) * _281.influences[_285].weight);
        PaletteEntry param_2 = _743;
        float3 param_3 = normal;
        blended_normal += (palette_direction(param_2, param_3) * _281.influences[_285].weight);
        PaletteEntry param_4 = _743;
        float3 param_5 = tangent;
        blended_tangent += (palette_direction(param_4, param_5) * _281.influences[_285].weight);
        total += _281.influences[_285].weight;
    }
    if (total <= 0.0)
    {
        return;
    }
    if (abs(total - 1.0) > 9.9999999747524270787835121154785e-07)
    {
        float _360 = 1.0 / total;
        blended_position *= _360;
        blended_normal *= _360;
        blended_tangent *= _360;
    }
    position = blended_position;
    normal = blended_normal;
    tangent = blended_tangent;
}

static inline __attribute__((always_inline))
float3 line_corner_position(thread const uint& vertex0, const device deform_lanes& _91, const device morph_deltas& _186, const device morph_weights& _218, const device deform_influences& _281, const device deform_palette& _298, const device line_vertices& _380, constant scene_vs& su)
{
    float3 position = float3(_380.line_vertex[vertex0].px, _380.line_vertex[vertex0].py, _380.line_vertex[vertex0].pz);
    bool _417 = su.camera_position.w > 0.5;
    bool _425;
    if (_417)
    {
        _425 = (_380.line_vertex[vertex0].tangent & 536870912u) != 0u;
    }
    else
    {
        _425 = _417;
    }
    if (_425)
    {
        float3 normal = float3(0.0);
        float3 tangent = float3(0.0);
        uint param = vertex0;
        uint4 param_1 = deform_lane(param, _91);
        float3 param_2 = position;
        float3 param_3 = normal;
        float3 param_4 = tangent;
        apply_deform(param_1, param_2, param_3, param_4, _186, _218, _281, _298);
        position = param_2;
        normal = param_3;
        tangent = param_4;
    }
    return position;
}

static inline __attribute__((always_inline))
float2 line_quad_corner(thread const uint& corner_index)
{
    return _464[corner_index];
}

static inline __attribute__((always_inline))
void emit_line_quad(thread float4& first, thread float4& second, thread const uint& corner_index, thread float4& gl_Position, thread float4& v_line, constant line_params& lu)
{
    uint param = corner_index;
    float2 _474 = line_quad_corner(param);
    float _477 = first.w;
    float _479 = first.z;
    float _480 = _477 - _479;
    float _486 = second.w - second.z;
    bool _488 = _480 < 0.0;
    bool _490 = _486 < 0.0;
    if (_488 && _490)
    {
        gl_Position = float4(2.0, 2.0, 2.0, 1.0);
        v_line = float4(0.0);
        return;
    }
    if (_488)
    {
        first = mix(first, second, float4(_480 / (_480 - _486)));
    }
    else
    {
        if (_490)
        {
            second = mix(second, first, float4(_486 / (_486 - _480)));
        }
    }
    float2 _540 = lu.params.xy * 0.5;
    float2 _562 = ((second.xy / float2(second.w)) * _540) - ((first.xy / float2(first.w)) * _540);
    float _565 = length(_562);
    float2 _570;
    if (_565 > 9.9999997473787516355514526367188e-05)
    {
        _570 = _562 / float2(_565);
    }
    else
    {
        _570 = float2(1.0, 0.0);
    }
    float _590 = 0.5 * lu.params.z;
    float _593 = fast::max(_590, 0.5);
    float _594 = _593 + 0.5;
    float _597 = _474.x;
    bool _603 = _597 < 0.5;
    float4 _608 = select(second, first, bool4(_603));
    float _614 = _474.y * _594;
    float2 _630 = _608.xy + ((((float2(-_570.y, _570.x) * _614) + (_570 * (((_597 * 2.0) - 1.0) * _594))) / _540) * _608.w);
    float4 _767 = _608;
    _767.x = _630.x;
    _767.y = _630.y;
    gl_Position = _767;
    float _644;
    if (_603)
    {
        _644 = (-0.5) - _593;
    }
    else
    {
        _644 = _565 + _594;
    }
    v_line = float4(_614, _644, _565, _590);
}

static inline __attribute__((always_inline))
float4 unpack_color(thread const uint& color)
{
    return float4(float(color & 255u), float((color >> uint(8)) & 255u), float((color >> uint(16)) & 255u), float(color >> uint(24))) * float4(0.0039215688593685626983642578125);
}

static inline __attribute__((always_inline))
float4 line_corner_color(thread const uint& vertex0, const device line_vertices& _380)
{
    uint param = _380.line_vertex[vertex0].color;
    return unpack_color(param);
}

vertex main0_out main0(constant scene_vs& su [[buffer(0)]], constant line_params& lu [[buffer(3)]], const device deform_influences& _281 [[buffer(8)]], const device deform_palette& _298 [[buffer(9)]], const device morph_deltas& _186 [[buffer(10)]], const device morph_weights& _218 [[buffer(11)]], const device line_vertices& _380 [[buffer(12)]], const device deform_lanes& _91 [[buffer(13)]], uint gl_VertexIndex [[vertex_id]])
{
    main0_out out = {};
    uint _661 = uint(int(gl_VertexIndex));
    uint _664 = _661 / 6u;
    uint _667 = 2u * _664;
    uint param = _667;
    uint param_1 = _667 + 1u;
    uint _696 = _661 - (_664 * 6u);
    float4 param_2 = su.view_projection * float4(line_corner_position(param, _91, _186, _218, _281, _298, _380, su), 1.0);
    float4 param_3 = su.view_projection * float4(line_corner_position(param_1, _91, _186, _218, _281, _298, _380, su), 1.0);
    uint param_4 = _696;
    emit_line_quad(param_2, param_3, param_4, out.gl_Position, out.v_line, lu);
    uint param_5 = _696;
    uint param_6 = _667 + uint(line_quad_corner(param_5).x);
    out.v_color = line_corner_color(param_6, _380);
    out.v_color.w *= lu.params.w;
    return out;
}

