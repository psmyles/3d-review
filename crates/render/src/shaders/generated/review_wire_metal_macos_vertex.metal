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

struct LineIndex
{
    uint index;
};

struct line_indices
{
    LineIndex line_index[1];
};

constant spvUnsafeArray<float2, 6> _429 = spvUnsafeArray<float2, 6>({ float2(0.0, -1.0), float2(1.0, -1.0), float2(1.0), float2(0.0, -1.0), float2(1.0), float2(0.0, 1.0) });

struct main0_out
{
    float4 v_line [[user(locn0)]];
    float4 v_color [[user(locn1)]];
    float4 gl_Position [[position]];
};

static inline __attribute__((always_inline))
uint4 deform_lane(thread const uint& vertex0, const device deform_lanes& _63)
{
    return uint4(_63.lanes[vertex0].influence_first, _63.lanes[vertex0].influence_count, _63.lanes[vertex0].morph_first, _63.lanes[vertex0].morph_count);
}

static inline __attribute__((always_inline))
float3 palette_point(thread const PaletteEntry& m, thread const float3& p)
{
    float4 _98 = float4(p, 1.0);
    return float3(dot(m.r0, _98), dot(m.r1, _98), dot(m.r2, _98));
}

static inline __attribute__((always_inline))
float3 palette_direction(thread const PaletteEntry& m, thread const float3& v)
{
    return float3(dot(m.r0.xyz, v), dot(m.r1.xyz, v), dot(m.r2.xyz, v));
}

static inline __attribute__((always_inline))
void apply_deform(thread const uint4& lane, thread float3& position, thread float3& normal, thread float3& tangent, const device morph_deltas& _159, const device morph_weights& _191, const device deform_influences& _254, const device deform_palette& _271)
{
    bool _139 = dot(normal, normal) > 9.9999999600419720025001879548654e-13;
    for (uint m = 0u; m < lane.w; m++)
    {
        uint _164 = lane.z + m;
        position += (float3(_159.morphs[_164].px, _159.morphs[_164].py, _159.morphs[_164].pz) * _191.weights[_159.morphs[_164].shape].value);
        if (_139)
        {
            normal += (float3(_159.morphs[_164].nx, _159.morphs[_164].ny, _159.morphs[_164].nz) * _191.weights[_159.morphs[_164].shape].value);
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
        uint _258 = lane.x + i;
        PaletteEntry _773 = PaletteEntry{ _271.palette[_254.influences[_258].entry].r0, _271.palette[_254.influences[_258].entry].r1, _271.palette[_254.influences[_258].entry].r2 };
        PaletteEntry param = _773;
        float3 param_1 = position;
        blended_position += (palette_point(param, param_1) * _254.influences[_258].weight);
        PaletteEntry param_2 = _773;
        float3 param_3 = normal;
        blended_normal += (palette_direction(param_2, param_3) * _254.influences[_258].weight);
        PaletteEntry param_4 = _773;
        float3 param_5 = tangent;
        blended_tangent += (palette_direction(param_4, param_5) * _254.influences[_258].weight);
        total += _254.influences[_258].weight;
    }
    if (total <= 0.0)
    {
        return;
    }
    if (abs(total - 1.0) > 9.9999999747524270787835121154785e-07)
    {
        float _333 = 1.0 / total;
        blended_position *= _333;
        blended_normal *= _333;
        blended_tangent *= _333;
    }
    position = blended_position;
    normal = blended_normal;
    tangent = blended_tangent;
}

static inline __attribute__((always_inline))
float3 line_corner_position(thread const uint& vertex0, const device deform_lanes& _63, const device morph_deltas& _159, const device morph_weights& _191, const device deform_influences& _254, const device deform_palette& _271, const device line_vertices& _353, constant scene_vs& su)
{
    float3 position = float3(_353.line_vertex[vertex0].px, _353.line_vertex[vertex0].py, _353.line_vertex[vertex0].pz);
    bool _390 = su.camera_position.w > 0.5;
    bool _398;
    if (_390)
    {
        _398 = (_353.line_vertex[vertex0].tangent & 536870912u) != 0u;
    }
    else
    {
        _398 = _390;
    }
    if (_398)
    {
        float3 normal = float3(0.0);
        float3 tangent = float3(0.0);
        uint param = vertex0;
        uint4 param_1 = deform_lane(param, _63);
        float3 param_2 = position;
        float3 param_3 = normal;
        float3 param_4 = tangent;
        apply_deform(param_1, param_2, param_3, param_4, _159, _191, _254, _271);
        position = param_2;
        normal = param_3;
        tangent = param_4;
    }
    return position;
}

static inline __attribute__((always_inline))
float2 line_quad_corner(thread const uint& corner_index)
{
    return _429[corner_index];
}

static inline __attribute__((always_inline))
void emit_line_quad(thread float4& first, thread float4& second, thread const uint& corner_index, thread float4& gl_Position, thread float4& v_line, constant line_params& lu)
{
    uint param = corner_index;
    float2 _439 = line_quad_corner(param);
    float _442 = first.w;
    float _444 = first.z;
    float _445 = _442 - _444;
    float _451 = second.w - second.z;
    bool _453 = _445 < 0.0;
    bool _455 = _451 < 0.0;
    if (_453 && _455)
    {
        gl_Position = float4(2.0, 2.0, 2.0, 1.0);
        v_line = float4(0.0);
        return;
    }
    if (_453)
    {
        first = mix(first, second, float4(_445 / (_445 - _451)));
    }
    else
    {
        if (_455)
        {
            second = mix(second, first, float4(_451 / (_451 - _445)));
        }
    }
    float2 _505 = lu.params.xy * 0.5;
    float2 _527 = ((second.xy / float2(second.w)) * _505) - ((first.xy / float2(first.w)) * _505);
    float _530 = length(_527);
    float2 _535;
    if (_530 > 9.9999997473787516355514526367188e-05)
    {
        _535 = _527 / float2(_530);
    }
    else
    {
        _535 = float2(1.0, 0.0);
    }
    float _555 = 0.5 * lu.params.z;
    float _558 = fast::max(_555, 0.5);
    float _559 = _558 + 0.5;
    float _562 = _439.x;
    bool _568 = _562 < 0.5;
    float4 _573 = select(second, first, bool4(_568));
    float _579 = _439.y * _559;
    float2 _595 = _573.xy + ((((float2(-_535.y, _535.x) * _579) + (_535 * (((_562 * 2.0) - 1.0) * _559))) / _505) * _573.w);
    float4 _797 = _573;
    _797.x = _595.x;
    _797.y = _595.y;
    gl_Position = _797;
    float _609;
    if (_568)
    {
        _609 = (-0.5) - _558;
    }
    else
    {
        _609 = _530 + _559;
    }
    v_line = float4(_579, _609, _530, _555);
}

static inline __attribute__((always_inline))
void thin_dense_edges(thread const uint& edge, thread float4& gl_Position, thread float4& v_line, constant line_params& lu, thread float4& v_color)
{
    float _629 = v_line.z / fast::max(lu.params.z, 1.0);
    if (lu.dense.x > 0.0)
    {
        float _640 = fast::min(_629 / lu.dense.x, 1.0);
        v_color.w *= (_640 * _640);
    }
    float _652 = _629 * 1.85185182094573974609375;
    float _657 = fast::clamp(_652 * _652, 0.25, 1.0);
    if (_657 >= 1.0)
    {
        return;
    }
    if ((float(edge * 2654435769u) * 2.3283064365386962890625e-10) >= _657)
    {
        gl_Position = float4(2.0, 2.0, 2.0, 1.0);
        return;
    }
    v_color.w = 1.0 - powr(fast::max(1.0 - v_color.w, 0.0), 1.0 / _657);
}

vertex main0_out main0(constant scene_vs& su [[buffer(0)]], constant line_params& lu [[buffer(3)]], const device deform_influences& _254 [[buffer(8)]], const device deform_palette& _271 [[buffer(9)]], const device morph_deltas& _159 [[buffer(10)]], const device morph_weights& _191 [[buffer(11)]], const device line_vertices& _353 [[buffer(12)]], const device line_indices& _702 [[buffer(13)]], const device deform_lanes& _63 [[buffer(14)]], uint gl_VertexIndex [[vertex_id]])
{
    main0_out out = {};
    uint _690 = uint(int(gl_VertexIndex));
    uint _693 = _690 / 6u;
    uint _704 = 2u * _693;
    uint param = _702.line_index[_704].index;
    uint param_1 = _702.line_index[_704 + 1u].index;
    float4 param_2 = su.view_projection * float4(line_corner_position(param, _63, _159, _191, _254, _271, _353, su), 1.0);
    float4 param_3 = su.view_projection * float4(line_corner_position(param_1, _63, _159, _191, _254, _271, _353, su), 1.0);
    uint param_4 = _690 - (_693 * 6u);
    emit_line_quad(param_2, param_3, param_4, out.gl_Position, out.v_line, lu);
    out.v_color = su.selection_color;
    out.v_color.w *= lu.params.w;
    uint param_5 = _693;
    thin_dense_edges(param_5, out.gl_Position, out.v_line, lu, out.v_color);
    return out;
}

