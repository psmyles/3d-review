struct UvPoint
{
    float u;
    float v;
};

struct UvTriangle
{
    uint a;
    uint b;
    uint c;
    uint color;
};

ByteAddressBuffer _49 : register(t0);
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

ByteAddressBuffer _99 : register(t1);

static float4 gl_Position;
static int gl_VertexIndex;
static float4 v_color;

struct SPIRV_Cross_Input
{
    uint gl_VertexIndex : SV_VertexID;
};

struct SPIRV_Cross_Output
{
    float4 v_color : TEXCOORD0;
    float4 gl_Position : SV_Position;
};

float4 uv_corner_position(uint corner)
{
    UvPoint _54;
    _54.u = asfloat(_49.Load(corner * 8 + 0));
    _54.v = asfloat(_49.Load(corner * 8 + 4));
    return mul(float4(_54.u, _54.v, 0.0f, 1.0f), su_view_projection);
}

float4 unpack_color(uint color)
{
    return float4(float(color & 255u), float((color >> uint(8)) & 255u), float((color >> uint(16)) & 255u), float(color >> uint(24))) * 0.0039215688593685626983642578125f.xxxx;
}

void vert_main()
{
    uint _82 = uint(gl_VertexIndex);
    uint _86 = _82 / 3u;
    uint _91 = _82 - (_86 * 3u);
    UvTriangle _103;
    _103.a = _99.Load(_86 * 16 + 0);
    _103.b = _99.Load(_86 * 16 + 4);
    _103.c = _99.Load(_86 * 16 + 8);
    _103.color = _99.Load(_86 * 16 + 12);
    uint _123;
    if (_91 == 0u)
    {
        _123 = _103.a;
    }
    else
    {
        uint _131;
        if (_91 == 1u)
        {
            _131 = _103.b;
        }
        else
        {
            _131 = _103.c;
        }
        _123 = _131;
    }
    uint param = _123;
    gl_Position = uv_corner_position(param);
    uint param_1 = _103.color;
    v_color = unpack_color(param_1);
}

SPIRV_Cross_Output main(SPIRV_Cross_Input stage_input)
{
    gl_VertexIndex = int(stage_input.gl_VertexIndex);
    vert_main();
    SPIRV_Cross_Output stage_output;
    stage_output.gl_Position = gl_Position;
    stage_output.v_color = v_color;
    return stage_output;
}
