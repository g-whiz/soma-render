import soma.constants;

static const float LARGEST_SERIES_ARGUMENT = 0.25;

public interface ISpectrum
{
    float at(float wavelength);
}

public struct SigmoidSpectrum : ISpectrum
{
    public float3 coefficients;

    public float at(float wavelength)
    {
        float position =
            (wavelength - SHORTEST_WAVELENGTH) / (LONGEST_WAVELENGTH - SHORTEST_WAVELENGTH);
        float x = (coefficients.x * position + coefficients.y) * position + coefficients.z;
        return saturate(0.5 + 0.5 * x / sqrt(1.0 + x * x));
    }
}

float averageDecay(float x)
{
    if (x > LARGEST_SERIES_ARGUMENT)
        return (1.0 - exp(-x)) / x;
    return 1.0 - x / 2.0 * (1.0 - x / 3.0 * (1.0 - x / 4.0 * (1.0 - x / 5.0 * (1.0 - x / 6.0))));
}

public struct BlackbodySpectrum : ISpectrum
{
    public float temperature;

    public float at(float wavelength)
    {
        float unit = SECOND_RADIATION_CONSTANT / temperature;
        float exponent = unit / wavelength;
        float longest = unit / LONGEST_WAVELENGTH;
        float difference =
            unit * (wavelength - LONGEST_WAVELENGTH) / (LONGEST_WAVELENGTH * wavelength);
        float ratio = LONGEST_WAVELENGTH / wavelength;
        return ratio * ratio * ratio * ratio * exp(difference)
            * averageDecay(longest) / averageDecay(exponent);
    }
}

public struct TabulatedSpectrum<let COUNT : int> : ISpectrum
{
    public float first;
    public float spacing;
    public float samples[COUNT];

    public float at(float wavelength)
    {
        static_assert(COUNT >= 2, "a tabulated spectrum needs at least two samples");
        float position = (wavelength - first) / spacing;
        if (!(position >= 0.0 && position <= float(COUNT - 1)))
            return 0.0;
        uint index = min(uint(position), uint(COUNT - 2));
        return lerp(samples[index], samples[index + 1], position - float(index));
    }
}

public struct DaylightSpectrum : ISpectrum
{
    public float at(float wavelength)
    {
        TabulatedSpectrum<DAYLIGHT_SAMPLES> table = {SHORTEST_WAVELENGTH, DAYLIGHT_SPACING, DAYLIGHT};
        return table.at(wavelength);
    }
}
