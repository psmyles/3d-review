#pragma clang diagnostic ignored "-Wmissing-prototypes"

#include <metal_stdlib>
#include <simd/simd.h>

using namespace metal;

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

struct UvTriangle
{
    uint a;
    uint b;
    uint c;
    uint color;
};

struct uv_triangles
{
    UvTriangle uv_triangle[1];
};

struct main0_out
{
    float4 v_color [[user(locn0)]];
    float4 gl_Position [[position]];
};

static inline __attribute__((always_inline))
float4 uv_corner_position(thread const uint& corner, const device uv_points& _49, constant scene_vs& su)
{
    return su.view_projection * float4(_49.uv_point[corner].u, _49.uv_point[corner].v, 0.0, 1.0);
}

static inline __attribute__((always_inline))
float4 unpack_color(thread const uint& color)
{
    return float4(float(color & 255u), float((color >> uint(8)) & 255u), float((color >> uint(16)) & 255u), float(color >> uint(24))) * float4(0.0039215688593685626983642578125);
}

vertex main0_out main0(constant scene_vs& su [[buffer(0)]], const device uv_points& _49 [[buffer(8)]], const device uv_triangles& _99 [[buffer(9)]], uint gl_VertexIndex [[vertex_id]])
{
    main0_out out = {};
    uint _82 = uint(int(gl_VertexIndex));
    uint _86 = _82 / 3u;
    uint _91 = _82 - (_86 * 3u);
    uint _123;
    if (_91 == 0u)
    {
        _123 = _99.uv_triangle[_86].a;
    }
    else
    {
        uint _131;
        if (_91 == 1u)
        {
            _131 = _99.uv_triangle[_86].b;
        }
        else
        {
            _131 = _99.uv_triangle[_86].c;
        }
        _123 = _131;
    }
    uint param = _123;
    out.gl_Position = uv_corner_position(param, _49, su);
    uint param_1 = _99.uv_triangle[_86].color;
    out.v_color = unpack_color(param_1);
    return out;
}

