struct UvPoint
{
    float u;
    float v;
};

struct LineIndex
{
    uint index;
};

static const float2 _76[6] = { float2(0.0f, -1.0f), float2(1.0f, -1.0f), 1.0f.xx, float2(0.0f, -1.0f), 1.0f.xx, float2(0.0f, 1.0f) };

ByteAddressBuffer _37 : register(t1);
cbuffer scene_vs : register(b0)
{
    row_major float4x4 su_view_projection : packoffset(c0);
    row_major float4x4 su_inv_view_projection : packoffset(c4);
    float4 su_render_options : packoffset(c8);
    float4 su_camera_position : packoffset(c9);
    float4 su_env_params : packoffset(c10);
    float4 su_projection_params : packoffset(c11);
    row_major float4x4 su_view : packoffset(c12);
    float4 su_selection_color : packoffset(c16);
};

cbuffer line_params : register(b3)
{
    float4 lu_params : packoffset(c0);
    float4 lu_dense : packoffset(c1);
};

ByteAddressBuffer _353 : register(t0);

static float4 gl_Position;
static int gl_VertexIndex;
static float4 v_line;
static float4 v_color;

struct SPIRV_Cross_Input
{
    uint gl_VertexIndex : SV_VertexID;
};

struct SPIRV_Cross_Output
{
    noperspective float4 v_line : TEXCOORD0;
    float4 v_color : TEXCOORD1;
    float4 gl_Position : SV_Position;
};

float4 uv_corner_position(uint corner)
{
    UvPoint _43;
    _43.u = asfloat(_37.Load(corner * 8 + 0));
    _43.v = asfloat(_37.Load(corner * 8 + 4));
    return mul(float4(_43.u, _43.v, 0.0f, 1.0f), su_view_projection);
}

float2 line_quad_corner(uint corner_index)
{
    return _76[corner_index];
}

void emit_line_quad(inout float4 first, inout float4 second, uint corner_index)
{
    uint param = corner_index;
    float2 _86 = line_quad_corner(param);
    float _90 = first.w;
    float _93 = first.z;
    float _94 = _90 - _93;
    float _100 = second.w - second.z;
    bool _103 = _94 < 0.0f;
    bool _105 = _100 < 0.0f;
    if (_103 && _105)
    {
        gl_Position = float4(2.0f, 2.0f, 2.0f, 1.0f);
        v_line = 0.0f.xxxx;
        return;
    }
    if (_103)
    {
        first = lerp(first, second, (_94 / (_94 - _100)).xxxx);
    }
    else
    {
        if (_105)
        {
            second = lerp(second, first, (_100 / (_100 - _94)).xxxx);
        }
    }
    float2 _157 = lu_params.xy * 0.5f;
    float2 _179 = ((second.xy / second.w.xx) * _157) - ((first.xy / first.w.xx) * _157);
    float _182 = length(_179);
    float2 _187;
    if (_182 > 9.9999997473787516355514526367188e-05f)
    {
        _187 = _179 / _182.xx;
    }
    else
    {
        _187 = float2(1.0f, 0.0f);
    }
    float _209 = 0.5f * lu_params.z;
    float _212 = max(_209, 0.5f);
    float _213 = _212 + 0.5f;
    float _216 = _86.x;
    bool _222 = _216 < 0.5f;
    bool4 _226 = _222.xxxx;
    float4 _227 = float4(_226.x ? first.x : second.x, _226.y ? first.y : second.y, _226.z ? first.z : second.z, _226.w ? first.w : second.w);
    float _233 = _86.y * _213;
    float2 _249 = _227.xy + ((((float2(-_187.y, _187.x) * _233) + (_187 * (((_216 * 2.0f) - 1.0f) * _213))) / _157) * _227.w);
    float4 _400 = _227;
    _400.x = _249.x;
    _400.y = _249.y;
    gl_Position = _400;
    float _263;
    if (_222)
    {
        _263 = (-0.5f) - _212;
    }
    else
    {
        _263 = _182 + _213;
    }
    v_line = float4(_233, _263, _182, _209);
}

void thin_dense_edges(uint edge)
{
    float _283 = v_line.z / max(lu_params.z, 1.0f);
    if (lu_dense.x > 0.0f)
    {
        float _294 = min(_283 / lu_dense.x, 1.0f);
        v_color.w *= (_294 * _294);
    }
    float _306 = _283 * 1.85185182094573974609375f;
    float _311 = clamp(_306 * _306, 0.25f, 1.0f);
    if (_311 >= 1.0f)
    {
        return;
    }
    if ((float(edge * 2654435769u) * 2.3283064365386962890625e-10f) >= _311)
    {
        gl_Position = float4(2.0f, 2.0f, 2.0f, 1.0f);
        return;
    }
    v_color.w = 1.0f - pow(max(1.0f - v_color.w, 0.0f), 1.0f / _311);
}

void vert_main()
{
    uint _344 = uint(gl_VertexIndex);
    uint _347 = _344 / 6u;
    uint _355 = 2u * _347;
    uint param = _353.Load(_355 * 4 + 0);
    uint param_1 = _353.Load((_355 + 1u) * 4 + 0);
    float4 param_2 = uv_corner_position(param);
    float4 param_3 = uv_corner_position(param_1);
    uint param_4 = _344 - (_347 * 6u);
    emit_line_quad(param_2, param_3, param_4);
    v_color = su_selection_color;
    v_color.w *= lu_params.w;
    uint param_5 = _347;
    thin_dense_edges(param_5);
}

SPIRV_Cross_Output main(SPIRV_Cross_Input stage_input)
{
    gl_VertexIndex = int(stage_input.gl_VertexIndex);
    vert_main();
    SPIRV_Cross_Output stage_output;
    stage_output.gl_Position = gl_Position;
    stage_output.v_line = v_line;
    stage_output.v_color = v_color;
    return stage_output;
}
