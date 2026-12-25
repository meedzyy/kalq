-- Participation gap across reporting economies
SELECT year,round(median(participation-female_participation),2) gap_pp,count(female_participation) n FROM economies WHERE year IN (2000,2024) GROUP BY year ORDER BY year;
