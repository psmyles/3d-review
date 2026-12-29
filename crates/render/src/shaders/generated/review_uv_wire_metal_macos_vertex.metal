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

struct UvPoint
{
    float u;
    float v;
};

struct uv_points
{
    UvPoint uv_point[1];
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

constant spvUnsafeArray<float2, 6> _76 = spvUnsafeArray<float2, 6>({ float2(0.0, -1.0), float2(1.0, -1.0), float2(1.0), float2(0.0, -1.0), float2(1.0), float2(0.0, 1.0) });

struct main0_out
{
    float4 v_line [[user(locn0)]];
    float4 v_color [[user(locn1)]];
    float4 gl_Position [[position]];
};

static inline __attribute__((always_inline))
float4 uv_corner_position(thread const uint& corner, const device uv_points& _37, constant scene_vs& su)
{
    return su.view_projection * float4(_37.uv_point[corner].u, _37.uv_point[corner].v, 0.0, 1.0);
}

static inline __attribute__((always_inline))
float2 line_quad_corner(thread const uint& corner_index)
{
    return _76[corner_index];
}

static inline __attribute__((always_inline))
void emit_line_quad(thread float4& first, thread float4& second, thread const uint& corner_index, thread float4& gl_Position, thread float4& v_line, constant line_params& lu)
{
    uint param = corner_index;
    float2 _86 = line_quad_corner(param);
    float _90 = first.w;
    float _93 = first.z;
    float _94 = _90 - _93;
    float _100 = second.w - second.z;
    bool _103 = _94 < 0.0;
    bool _105 = _100 < 0.0;
    if (_103 && _105)
    {
        gl_Position = float4(2.0, 2.0, 2.0, 1.0);
        v_line = float4(0.0);
        return;
    }
    if (_103)
    {
        first = mix(first, second, float4(_94 / (_94 - _100)));
    }
    else
    {
        if (_105)
        {
            second = mix(second, first, float4(_100 / (_100 - _94)));
        }
    }
    float2 _157 = lu.params.xy * 0.5;
    float2 _179 = ((second.xy / float2(second.w)) * _157) - ((first.xy / float2(first.w)) * _157);
    float _182 = length(_179);
    float2 _187;
    if (_182 > 9.9999997473787516355514526367188e-05)
    {
        _187 = _179 / float2(_182);
    }
    else
    {
        _187 = float2(1.0, 0.0);
    }
    float _209 = 0.5 * lu.params.z;
    float _212 = fast::max(_209, 0.5);
    float _213 = _212 + 0.5;
    float _216 = _86.x;
    bool _222 = _216 < 0.5;
    float4 _227 = select(second, first, bool4(_222));
    float _233 = _86.y * _213;
    float2 _249 = _227.xy + ((((float2(-_187.y, _187.x) * _233) + (_187 * (((_216 * 2.0) - 1.0) * _213))) / _157) * _227.w);
    float4 _400 = _227;
    _400.x = _249.x;
    _400.y = _249.y;
    gl_Position = _400;
    float _263;
    if (_222)
    {
        _263 = (-0.5) - _212;
    }
    else
    {
        _263 = _182 + _213;
    }
    v_line = float4(_233, _263, _182, _209);
}

static inline __attribute__((always_inline))
void thin_dense_edges(thread const uint& edge, thread float4& gl_Position, thread float4& v_line, constant line_params& lu, thread float4& v_color)
{
    float _283 = v_line.z / fast::max(lu.params.z, 1.0);
    if (lu.dense.x > 0.0)
    {
        float _294 = fast::min(_283 / lu.dense.x, 1.0);
        v_color.w *= (_294 * _294);
    }
    float _306 = _283 * 1.85185182094573974609375;
    float _311 = fast::clamp(_306 * _306, 0.25, 1.0);
    if (_311 >= 1.0)
    {
        return;
    }
    if ((float(edge * 2654435769u) * 2.3283064365386962890625e-10) >= _311)
    {
        gl_Position = float4(2.0, 2.0, 2.0, 1.0);
        return;
    }
    v_color.w = 1.0 - powr(fast::max(1.0 - v_color.w, 0.0), 1.0 / _311);
}

vertex main0_out main0(constant scene_vs& su [[buffer(0)]], constant line_params& lu [[buffer(3)]], const device line_indices& _353 [[buffer(8)]], const device uv_points& _37 [[buffer(9)]], uint gl_VertexIndex [[vertex_id]])
{
    main0_out out = {};
    uint _344 = uint(int(gl_VertexIndex));
    uint _347 = _344 / 6u;
    uint _355 = 2u * _347;
    uint param = _353.line_index[_355].index;
    uint param_1 = _353.line_index[_355 + 1u].index;
    float4 param_2 = uv_corner_position(param, _37, su);
    float4 param_3 = uv_corner_position(param_1, _37, su);
    uint param_4 = _344 - (_347 * 6u);
    emit_line_quad(param_2, param_3, param_4, out.gl_Position, out.v_line, lu);
    out.v_color = su.selection_color;
    out.v_color.w *= lu.params.w;
    uint param_5 = _347;
    thin_dense_edges(param_5, out.gl_Position, out.v_line, lu, out.v_color);
    return out;
}

