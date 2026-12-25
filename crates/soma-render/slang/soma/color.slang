public struct SpectrumRecord
{
    public float4 coefficients;
    public float4 rgb;
}

public interface IColor
{
    associatedtype Domain;
    static This evaluate(SpectrumRecord spectrum, Domain domain);
    static float3 toWorkingRgb(This value, Domain domain);
}

public struct Rgb : IColor
{
    public struct Domain
    {
    }

    public float3 value;

    public static Rgb evaluate(SpectrumRecord spectrum, Domain domain)
    {
        Rgb color;
        color.value = spectrum.rgb.xyz;
        return color;
    }

    public static float3 toWorkingRgb(Rgb value, Domain domain)
    {
        return value.value;
    }
}
